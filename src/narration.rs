// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Record narration while the film plays.
//!
//! Press record: the timeline plays from the playhead, the microphone is
//! recorded to a WAV file next to the project, and a live meter plus a
//! scrolling waveform show under the audio tracks. Press stop: the take is
//! dropped onto the Narration track exactly where it started.
//!
//! Use headphones, or the speakers will be recorded too. The Narration
//! track is muted while recording so an older take doesn't play under you.

use gst::prelude::*;
use std::path::PathBuf;

pub struct Recorder {
    pipeline: gst::Pipeline,
    pub path: PathBuf,
    /// Timeline time the take started at.
    pub start_at: f64,
    /// Seconds recorded before the film began to play. Known once it does.
    pub head: Option<f64>,
    started: std::time::Instant,
}

/// The source to use: PipeWire if present, else whatever is the default.
fn source() -> &'static str {
    if gst::ElementFactory::find("pipewiresrc").is_some() {
        "pipewiresrc"
    } else {
        "autoaudiosrc"
    }
}

pub fn takes_dir() -> PathBuf {
    let base = dirs::audio_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Phosphor Film").join("Narration")
}

impl Recorder {
    /// Start recording. Level messages (`level` element, every 50 ms) arrive
    /// on the pipeline bus; read them with `levels`.
    pub fn start(start_at: f64) -> Result<Recorder, String> {
        let dir = takes_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("can't create {}: {e}", dir.display()))?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = dir.join(format!("narration-{stamp}.wav"));
        let desc = format!(
            "{} ! audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=1,format=S24LE ! \
             level name=level interval=50000000 post-messages=true ! wavenc ! filesink name=sink",
            source()
        );
        let pipeline = gst::parse::launch(&desc)
            .map_err(|e| format!("microphone not available: {e}"))?
            .downcast::<gst::Pipeline>()
            .map_err(|_| "not a pipeline")?;
        pipeline
            .by_name("sink")
            .ok_or("no sink")?
            .set_property("location", path.to_string_lossy().to_string());
        pipeline
            .set_state(gst::State::Playing)
            .map_err(|e| format!("couldn't start the microphone: {e}"))?;
        Ok(Recorder {
            pipeline,
            path,
            start_at,
            head: None,
            started: std::time::Instant::now(),
        })
    }

    pub fn elapsed(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Drain level messages: peak dB values since the last call.
    pub fn levels(&self) -> Vec<f64> {
        let mut out = Vec::new();
        let Some(bus) = self.pipeline.bus() else {
            return out;
        };
        while let Some(msg) = bus.pop() {
            if let gst::MessageView::Element(e) = msg.view() {
                if let Some(s) = e.structure() {
                    if s.name() == "level" {
                        if let Ok(peaks) = s.get::<glib::ValueArray>("peak") {
                            if let Some(v) = peaks.iter().next().and_then(|v| v.get::<f64>().ok()) {
                                out.push(v);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// Finish the file (EOS so the WAV header is written) and return its
    /// path and length in seconds.
    pub fn stop(self) -> Result<(PathBuf, f64), String> {
        let len = self.elapsed();
        self.pipeline.send_event(gst::event::Eos::new());
        if let Some(bus) = self.pipeline.bus() {
            let _ = bus.timed_pop_filtered(
                gst::ClockTime::from_seconds(5),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            );
        }
        let _ = self.pipeline.set_state(gst::State::Null);
        if !self.path.exists() {
            return Err("the take wasn't saved".into());
        }
        Ok((self.path.clone(), len))
    }
}

use gst::glib;

/// dB peak to 0..1 for a meter (-60 dB = 0).
pub fn meter_fraction(db: f64) -> f64 {
    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_scale() {
        assert_eq!(meter_fraction(-80.0), 0.0);
        assert_eq!(meter_fraction(0.0), 1.0);
        assert!((meter_fraction(-30.0) - 0.5).abs() < 1e-9);
    }
}
