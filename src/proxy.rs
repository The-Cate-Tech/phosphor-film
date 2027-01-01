// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2027 Dennis Walter Godowsky
//! Smooth copies: small stand-ins for camera files too heavy to edit
//! smoothly (6K, 10-bit 4:2:2). The viewer plays the copy; exports always
//! read the original. Copies live in the cache folder, can be thrown away
//! at any time and are made again when needed (docs/DECISIONS.md D55).

use gst::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Copies are no larger than this (full HD).
pub const MAX_W: u32 = 1920;
pub const MAX_H: u32 = 1080;

pub fn dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("phosphor-film")
        .join("copies")
}

/// Size of the copy for a file of this size: same shape, even numbers.
pub fn dims(w: u32, h: u32) -> (u32, u32) {
    let (w, h) = (w.max(2) as f64, h.max(2) as f64);
    let k = (MAX_W as f64 / w).min(MAX_H as f64 / h).min(1.0);
    let even = |v: f64| (((v * k) / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}

/// More picture than full HD: worth a copy whatever the format.
pub fn big(w: u32, h: u32) -> bool {
    w as u64 * h as u64 > 1920 * 1088
}

/// Formats no graphics card decodes, so the processor does it all.
pub fn hard_format(depth: u32, chroma: &str) -> bool {
    depth > 8 && chroma != "4:2:0"
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Where the copy of this file is (or would be). Changing the file gives it
/// a new place, so a stale copy is never shown. None: the file is gone.
pub fn file_in(dir: &Path, path: &Path) -> Option<PathBuf> {
    let m = std::fs::metadata(path).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let key = format!("{}|{}|{t}", path.display(), m.len());
    Some(dir.join(format!("{:016x}.mkv", fnv(&key))))
}

/// A finished copy of this file, and its size.
pub fn ready_in(dir: &Path, path: &Path, w: u32, h: u32) -> Option<(PathBuf, u32, u32)> {
    let f = file_in(dir, path)?;
    let (cw, ch) = dims(w, h);
    f.is_file().then_some((f, cw, ch))
}

pub fn ready(path: &Path, w: u32, h: u32) -> Option<(PathBuf, u32, u32)> {
    ready_in(&dir(), path, w, h)
}

/// Bytes the copies take.
pub fn size_on_disk() -> u64 {
    std::fs::read_dir(dir())
        .map(|d| {
            d.flatten()
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

/// Throw every finished copy away. Returns how many bytes that freed.
pub fn clear() -> u64 {
    let mut n = 0;
    if let Ok(d) = std::fs::read_dir(dir()) {
        for e in d.flatten() {
            // One still being written is left to finish.
            if e.path().extension().is_some_and(|x| x == "mkv") {
                n += e.metadata().map(|m| m.len()).unwrap_or(0);
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    n
}

/// Half-made copies left by a crash or a closed window.
pub fn tidy() {
    if let Ok(d) = std::fs::read_dir(dir()) {
        for e in d.flatten() {
            if e.path().extension().is_some_and(|x| x == "part") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

pub fn human(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

/// Make the copy of `path` (whose picture is `w`×`h`) in `dir`.
/// `progress` gets 0..=100; setting `cancel` stops and removes the part.
pub fn make_in(
    dir: &Path,
    path: &Path,
    w: u32,
    h: u32,
    has_audio: bool,
    progress: &AtomicU32,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let out = file_in(dir, path).ok_or("the file is gone")?;
    if out.is_file() {
        return Ok(out);
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = out.with_extension("part");
    let (cw, ch) = dims(w, h);
    let esc = |p: &Path| {
        p.display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    };
    // JPEG pictures: every frame stands alone, so scrubbing is instant, and
    // the encoder is part of GStreamer's base set on every distribution.
    // JPEG has its own way of storing colour (full range, BT.601). Say so,
    // or the camera's BT.709 numbers are written as they are and every
    // colour in the copy comes back a little wrong.
    let mut desc = format!(
        "uridecodebin uri=\"{}\" name=d \
         d. ! queue ! videoconvert ! videoscale add-borders=false ! \
         video/x-raw,format=I420,width={cw},height={ch},colorimetry=(string)1:4:0:0 ! jpegenc quality=82 ! queue ! m. \
         matroskamux name=m ! filesink location=\"{}\"",
        crate::media::to_uri(path).replace('"', "%22"),
        esc(&part)
    );
    if has_audio {
        desc.push_str(" d. ! queue ! audioconvert ! audio/x-raw,format=S16LE ! queue ! m.");
    }
    let pipeline = gst::parse::launch(&desc)
        .map_err(|e| e.to_string())?
        .downcast::<gst::Pipeline>()
        .map_err(|_| "not a pipeline".to_string())?;
    crate::media::tame_decoders(&pipeline);
    let bus = pipeline.bus().ok_or("no bus")?;
    let fail = |why: String| {
        let _ = pipeline.set_state(gst::State::Null);
        let _ = std::fs::remove_file(&part);
        Err(why)
    };
    if pipeline.set_state(gst::State::Playing).is_err() {
        return fail("can't read this file".into());
    }
    loop {
        if cancel.load(Ordering::Relaxed) {
            return fail("stopped".into());
        }
        match bus.timed_pop(gst::ClockTime::from_mseconds(200)) {
            Some(msg) => match msg.view() {
                gst::MessageView::Eos(_) => break,
                gst::MessageView::Error(e) => return fail(e.error().to_string()),
                _ => {}
            },
            None => {
                let pos = pipeline.query_position::<gst::ClockTime>();
                let dur = pipeline.query_duration::<gst::ClockTime>();
                if let (Some(p), Some(d)) = (pos, dur) {
                    if d.nseconds() > 0 {
                        let pc = (p.nseconds() * 100 / d.nseconds()).min(99) as u32;
                        progress.store(pc, Ordering::Relaxed);
                    }
                }
            }
        }
    }
    let _ = pipeline.set_state(gst::State::Null);
    std::fs::rename(&part, &out).map_err(|e| e.to_string())?;
    progress.store(100, Ordering::Relaxed);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_keep_the_shape() {
        assert_eq!(dims(5952, 3968), (1620, 1080)); // S5II open gate, 3:2
        assert_eq!(dims(5952, 3136), (1920, 1012)); // 6K 17:9
        assert_eq!(dims(3840, 2160), (1920, 1080));
        assert_eq!(dims(2160, 3840), (608, 1080)); // upright phone clip
        assert_eq!(dims(1920, 1080), (1920, 1080));
        assert_eq!(dims(1279, 719), (1280, 720)); // never odd
        for (w, h) in [(5952, 3968), (4096, 2160), (3328, 2496), (2160, 3840)] {
            let (cw, ch) = dims(w, h);
            let (a, b) = (w as f64 / h as f64, cw as f64 / ch as f64);
            assert!((a - b).abs() / a < 0.004, "{w}x{h} -> {cw}x{ch}");
        }
    }

    #[test]
    fn what_needs_a_copy() {
        assert!(big(3840, 2160) && big(5952, 3968) && big(2160, 3840));
        assert!(!big(1920, 1080) && !big(1920, 1088) && !big(1280, 720));
        assert!(hard_format(10, "4:2:2") && !hard_format(10, "4:2:0"));
        assert!(!hard_format(8, "4:2:2"));
    }

    #[test]
    fn a_changed_file_gets_a_new_copy() {
        let d = std::env::temp_dir().join(format!("pf-proxy-key-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("clip.mov");
        std::fs::write(&f, b"one").unwrap();
        let a = file_in(&d, &f).unwrap();
        assert_eq!(a, file_in(&d, &f).unwrap());
        std::fs::write(&f, b"longer").unwrap();
        assert_ne!(a, file_in(&d, &f).unwrap());
        assert!(file_in(&d, &d.join("gone.mov")).is_none());
        assert!(ready_in(&d, &f, 3840, 2160).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
