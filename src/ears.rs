// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Captions by ear. Film mixes the timeline's sound into a temporary WAV
//! (so cuts, speed changes and dubs are already in it), hands it to a speech
//! model on this machine, and turns what comes back into short captions the
//! user can correct. Nothing leaves the computer.

use crate::captions::Caption;
use crate::engines::Ears;
use crate::project::Project;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// (name, whisper code). "" = let the model work it out.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("Work it out", ""),
    ("English", "en"),
    ("Spanish", "es"),
    ("French", "fr"),
    ("German", "de"),
    ("Italian", "it"),
    ("Portuguese", "pt"),
    ("Polish", "pl"),
    ("Dutch", "nl"),
    ("Latin", "la"),
    ("Ukrainian", "uk"),
    ("Russian", "ru"),
    ("Arabic", "ar"),
    ("Hindi", "hi"),
    ("Tagalog", "tl"),
    ("Vietnamese", "vi"),
    ("Chinese", "zh"),
    ("Japanese", "ja"),
    ("Korean", "ko"),
];

const FASTER_WHISPER: &str = r#"
import json, os, sys, wave
os.environ["HF_HUB_OFFLINE"] = "1"
import numpy as np
from faster_whisper import WhisperModel
model, path, lang = sys.argv[1:4]
# Read the sound ourselves: faster-whisper's decoder (PyAV) changes too often.
with wave.open(path) as f:
    wav = np.frombuffer(f.readframes(f.getnframes()), dtype="<i2").astype(np.float32) / 32768.0
def run(device, kind):
    m = WhisperModel(model, device=device, compute_type=kind, local_files_only=True)
    segs, info = m.transcribe(wav, language=lang or None, beam_size=5,
                              word_timestamps=True, vad_filter=True)
    for s in segs:
        words = [[w.start, w.end, w.word] for w in (s.words or [])]
        print(json.dumps({"start": s.start, "end": s.end, "text": s.text, "words": words}), flush=True)
run("cpu", "int8")
"#;

/// A spoken stretch as a model reports it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Heard {
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// (start, end, word), when the model gives them.
    pub words: Vec<(f64, f64, String)>,
}

/// Stops a running job from another thread.
#[derive(Clone, Default)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl Cancel {
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        if let Some(c) = self.child.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// Most letters in one caption, and the longest it may stay up.
const MAX_CHARS: usize = 74;
const MAX_SECS: f64 = 6.0;

/// Cut what was heard into captions a person can read in time.
pub fn to_captions(heard: &[Heard]) -> Vec<Caption> {
    let mut out: Vec<Caption> = Vec::new();
    for h in heard {
        let text = h.text.trim();
        // Models write "[BLANK_AUDIO]" or "(music)" for silence and noise.
        let bare = text.trim_matches(|c: char| !c.is_alphanumeric());
        let noise = (text.starts_with('[') && text.ends_with(']'))
            || (text.starts_with('(') && text.ends_with(')'));
        if bare.is_empty() || noise || h.end <= h.start {
            continue;
        }
        let words: Vec<(f64, f64, String)> = if h.words.is_empty() {
            // No word times: share the stretch out by letters.
            let ws: Vec<&str> = text.split_whitespace().collect();
            let total: usize = ws.iter().map(|w| w.chars().count() + 1).sum();
            let mut at = h.start;
            ws.iter()
                .map(|w| {
                    let d = (h.end - h.start) * (w.chars().count() + 1) as f64 / total as f64;
                    let r = (at, at + d, w.to_string());
                    at += d;
                    r
                })
                .collect()
        } else {
            h.words
                .iter()
                .map(|w| (w.0, w.1, w.2.trim().to_string()))
                .filter(|w| !w.2.is_empty())
                .collect()
        };
        let mut cur: Option<Caption> = None;
        for (a, b, w) in words {
            let full = cur.as_ref().is_some_and(|c| {
                c.text.chars().count() + 1 + w.chars().count() > MAX_CHARS
                    || b - c.start > MAX_SECS
                    || (c.text.ends_with(['.', '?', '!']) && c.text.chars().count() > 24)
            });
            if full {
                out.extend(cur.take());
            }
            match &mut cur {
                Some(c) => {
                    c.text.push(' ');
                    c.text.push_str(&w);
                    c.end = b.max(c.end);
                }
                None => {
                    cur = Some(Caption {
                        start: a.max(0.0),
                        end: b.max(a + 0.3),
                        text: w,
                    })
                }
            }
        }
        out.extend(cur);
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    for i in 1..out.len() {
        if out[i - 1].end > out[i].start {
            out[i - 1].end = out[i].start.max(out[i - 1].start + 0.1);
        }
    }
    out
}

/// Listen to the whole film. Slow: run it off the GUI thread.
/// `progress` gets 0..=1 and the newest words.
pub fn listen(
    p: &Project,
    ears: &Ears,
    language: &str,
    cancel: &Cancel,
    mut progress: impl FnMut(f64, &str),
) -> Result<Vec<Caption>, String> {
    let dur = p.duration();
    if dur <= 0.0 {
        return Err("there's nothing on the timeline to listen to".into());
    }
    let dir = std::env::temp_dir().join(format!("phosphor-film-ears-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let _clean = Clean(dir.clone());
    let wav = dir.join("film.wav");
    let mut plan = crate::export::plan(
        crate::export::Preset::Sound {
            format: crate::export::SoundFormat::Wav,
        },
        dur,
        2,
        2,
        &[],
    )?;
    plan.audio_caps = "audio/x-raw,format=S16LE,rate=16000,channels=1".into();
    crate::timeline::render_blocking(p, &plan, &wav, false, |f| progress(f * 0.1, ""))?;
    if cancel.is_cancelled() {
        return Err("stopped".into());
    }
    let heard = match ears {
        Ears::Phosphor { python, model } => {
            let mut c = Command::new(python);
            c.args(["-I", "-c", FASTER_WHISPER])
                .arg(model)
                .arg(&wav)
                .arg(language);
            run(c, cancel, |line| {
                let v: serde_json::Value = serde_json::from_str(line).ok()?;
                let h = Heard {
                    start: v["start"].as_f64()?,
                    end: v["end"].as_f64()?,
                    text: v["text"].as_str()?.to_string(),
                    words: v["words"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|w| {
                                    Some((
                                        w[0].as_f64()?,
                                        w[1].as_f64()?,
                                        w[2].as_str()?.to_string(),
                                    ))
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                };
                progress(0.1 + 0.9 * (h.end / dur).clamp(0.0, 1.0), &h.text);
                Some(h)
            })?
        }
        Ears::WhisperCpp { exe, model } => {
            let mut c = Command::new(exe);
            c.arg("-m").arg(model).arg("-f").arg(&wav);
            c.args([
                "-l",
                if language.is_empty() {
                    "auto"
                } else {
                    language
                },
            ]);
            let mut heard = run(c, cancel, |line| {
                let h = whisper_cpp_line(line)?;
                progress(0.1 + 0.9 * (h.end / dur).clamp(0.0, 1.0), &h.text);
                Some(h)
            })?;
            // whisper.cpp stretches lines over the silence around them.
            let loud = loudness(&wav);
            for h in heard.iter_mut() {
                (h.start, h.end) = tighten(&loud, h.start, h.end);
            }
            heard
        }
    };
    let mut caps = to_captions(&heard);
    caps.retain(|c| c.start < dur);
    for c in caps.iter_mut() {
        c.end = c.end.min(dur);
    }
    Ok(caps)
}

const STEP: f64 = 0.05;

/// Peak level of each 50 ms of a 16 kHz mono 16-bit WAV.
fn loudness(wav: &Path) -> Vec<f32> {
    let data = std::fs::read(wav).unwrap_or_default();
    let start = data
        .windows(4)
        .position(|w| w == b"data")
        .map(|i| i + 8)
        .unwrap_or(44)
        .min(data.len());
    data[start..]
        .chunks((16000.0 * STEP) as usize * 2)
        .map(|c| {
            c.chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() as f32 / 32768.0)
                .fold(0.0, f32::max)
        })
        .collect()
}

/// Shrink [a, b) to where there is sound.
fn tighten(loud: &[f32], a: f64, b: f64) -> (f64, f64) {
    let peak = loud.iter().copied().fold(0.0, f32::max);
    let floor = (peak * 0.04).max(0.003);
    let (i, j) = (
        (a / STEP) as usize,
        ((b / STEP).ceil() as usize).min(loud.len()),
    );
    if i >= j {
        return (a, b);
    }
    let Some(first) = (i..j).find(|&k| loud[k] > floor) else {
        return (a, b);
    };
    let last = (i..j).rev().find(|&k| loud[k] > floor).unwrap_or(j - 1);
    (
        a.max(first as f64 * STEP),
        b.min((last + 2) as f64 * STEP).max(a + 0.1),
    )
}

/// "[00:00:01.000 --> 00:00:03.500]   Hello there"
fn whisper_cpp_line(line: &str) -> Option<Heard> {
    let rest = line.trim().strip_prefix('[')?;
    let (times, text) = rest.split_once(']')?;
    let (a, b) = times.split_once("-->")?;
    let t = |s: &str| -> Option<f64> {
        s.trim()
            .split(':')
            .try_fold(0.0, |acc, p| Some(acc * 60.0 + p.parse::<f64>().ok()?))
    };
    Some(Heard {
        start: t(a)?,
        end: t(b)?,
        text: text.trim().to_string(),
        words: vec![],
    })
}

struct Clean(std::path::PathBuf);
impl Drop for Clean {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(
    mut c: Command,
    cancel: &Cancel,
    mut line: impl FnMut(&str) -> Option<Heard>,
) -> Result<Vec<Heard>, String> {
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c
        .spawn()
        .map_err(|e| format!("the speech engine didn't start: {e}"))?;
    let out = child.stdout.take().ok_or("no output")?;
    let err = child.stderr.take().ok_or("no output")?;
    *cancel.child.lock().unwrap() = Some(child);
    if cancel.is_cancelled() {
        cancel.cancel();
    }
    // Drain stderr on the side: a full pipe would freeze the engine.
    let errs = std::thread::spawn(move || {
        let mut last = Vec::new();
        for l in BufReader::new(err).lines().map_while(Result::ok) {
            last.push(l);
            if last.len() > 20 {
                last.remove(0);
            }
        }
        last
    });
    let mut heard = Vec::new();
    for l in BufReader::new(out).lines().map_while(Result::ok) {
        heard.extend(line(&l));
    }
    let status = cancel
        .child
        .lock()
        .unwrap()
        .take()
        .ok_or("no engine")?
        .wait()
        .map_err(|e| e.to_string())?;
    let errs = errs.join().unwrap_or_default();
    if cancel.is_cancelled() {
        return Err("stopped".into());
    }
    if !status.success() {
        return Err(format!(
            "the speech engine gave up: {}",
            errs.iter()
                .rev()
                .find(|l| !l.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| status.to_string())
        ));
    }
    Ok(heard)
}

/// Is this a model file whisper.cpp can load? GGUF files aren't.
pub fn check_model(p: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut m = [0u8; 4];
    std::fs::File::open(p)
        .and_then(|mut f| f.read_exact(&mut m))
        .map_err(|e| e.to_string())?;
    match &m {
        b"lmgg" => Ok(()),
        b"GGUF" => Err(
            "that's a chat model. Load it in the Assistant; captions need a Whisper model (ggml-….bin)"
                .into(),
        ),
        _ => Err("that isn't a Whisper model file (ggml-….bin)".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_whisper_cpp_lines() {
        let h = whisper_cpp_line("[00:01:01.500 --> 00:01:03.250]   Hello there").unwrap();
        assert_eq!((h.start, h.end), (61.5, 63.25));
        assert_eq!(h.text, "Hello there");
        assert!(whisper_cpp_line("whisper_init: loading").is_none());
    }

    #[test]
    fn silence_around_a_line_is_trimmed() {
        let mut l = vec![0.0f32; 200];
        l[100..150].fill(0.5);
        let (a, b) = tighten(&l, 0.0, 10.0);
        assert!((a - 5.0).abs() < 0.06 && (b - 7.55).abs() < 0.06, "{a} {b}");
        assert_eq!(tighten(&l, 0.0, 1.0), (0.0, 1.0));
        assert_eq!(tighten(&[], 0.0, 1.0), (0.0, 1.0));
    }

    #[test]
    fn long_speech_becomes_short_captions() {
        let text = "This is a long sentence that keeps going and going. And here is another one that also has a fair few words in it, honestly.";
        let c = to_captions(&[Heard {
            start: 0.0,
            end: 12.0,
            text: text.into(),
            words: vec![],
        }]);
        assert!(c.len() >= 2, "{c:?}");
        assert!(c.iter().all(|c| c.text.chars().count() <= MAX_CHARS));
        assert!(c.iter().all(|c| c.end - c.start <= MAX_SECS + 0.5));
        assert!(c.windows(2).all(|w| w[0].end <= w[1].start + 1e-9));
        assert_eq!(
            c.iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            text
        );
    }

    #[test]
    fn silence_makes_no_captions() {
        let quiet = |t: &str| Heard {
            start: 0.0,
            end: 2.0,
            text: t.into(),
            words: vec![],
        };
        assert!(
            to_captions(&[quiet(" [BLANK_AUDIO]"), quiet("(music)"), quiet(" ...")]).is_empty()
        );
    }
}
