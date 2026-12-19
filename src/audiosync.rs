// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Automatic audio sync ("line up the clap").
//!
//! How it works, in plain terms (docs/AUDIO-SYNC.md has the detail):
//!   1. Each clip's sound is decoded to mono at 8 kHz (first 3 minutes).
//!   2. It is turned into an "onset" curve: how sharply the loudness jumps,
//!      every 2.5 ms. A clapperboard, a hand clap or a door slam is a tall,
//!      narrow spike in this curve.
//!   3. The curves of the camera clip and the other recording are slid past
//!      each other (cross-correlation, done with an FFT) and the slide where
//!      the spikes line up best wins.
//!   4. The answer is refined to the sample on the 8 kHz waveform itself.
//!   5. A confidence score compares the best match with the runner-up. Low
//!      confidence is shown to the user instead of silently moving the clip.

use rustfft::{num_complex::Complex, FftPlanner};

pub const ANALYSIS_RATE: u32 = 8000;
/// 2.5 ms hops.
pub const HOP: usize = 20;
/// How much of each clip is analysed.
pub const ANALYSIS_SECONDS: f64 = 180.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyncResult {
    /// Seconds to delay `other` so it lines up with `reference`.
    /// Negative = `other` must start earlier (trimmed at its head).
    pub offset_s: f64,
    /// 0.0..=1.0. Under `CONFIDENT` the UI asks before moving anything.
    pub confidence: f64,
}

pub const CONFIDENT: f64 = 0.35;

/// Onset-strength curve: positive jumps in log energy, one value per hop.
pub fn onset_curve(samples: &[f32], hop: usize) -> Vec<f32> {
    let frames = samples.len() / hop;
    let mut energy = Vec::with_capacity(frames);
    for f in 0..frames {
        let s = &samples[f * hop..(f + 1) * hop];
        let e: f32 = s.iter().map(|x| x * x).sum::<f32>() / hop as f32;
        energy.push((e + 1e-9).ln());
    }
    let mut onset = vec![0f32; frames];
    for i in 1..frames {
        onset[i] = (energy[i] - energy[i - 1]).max(0.0);
    }
    // Remove the slow-moving average so steady noise doesn't dominate.
    let win = 40usize;
    let mut out = vec![0f32; frames];
    let mut acc = 0f32;
    for i in 0..frames {
        acc += onset[i];
        if i >= win {
            acc -= onset[i - win];
        }
        let mean = acc / win.min(i + 1) as f32;
        out[i] = (onset[i] - mean).max(0.0);
    }
    out
}

/// Full cross-correlation of `a` and `b` via FFT.
/// Returns c[k] for lags k in -(b.len()-1) ..= a.len()-1, stored with index
/// k + b.len() - 1. A peak at lag L means a[n + L] ~ b[n].
fn xcorr(a: &[f32], b: &[f32]) -> Vec<f32> {
    let n = (a.len() + b.len()).next_power_of_two();
    let mut planner = FftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(n);
    let inv = planner.plan_fft_inverse(n);
    let mut fa: Vec<Complex<f32>> = a.iter().map(|&x| Complex::new(x, 0.0)).collect();
    fa.resize(n, Complex::new(0.0, 0.0));
    let mut fb: Vec<Complex<f32>> = b.iter().map(|&x| Complex::new(x, 0.0)).collect();
    fb.resize(n, Complex::new(0.0, 0.0));
    fwd.process(&mut fa);
    fwd.process(&mut fb);
    for i in 0..n {
        fa[i] *= fb[i].conj();
    }
    inv.process(&mut fa);
    let total = a.len() + b.len() - 1;
    let mut out = Vec::with_capacity(total);
    // Negative lags wrap to the end of the buffer.
    for k in 0..total {
        let lag = k as isize - (b.len() as isize - 1);
        let idx = if lag < 0 {
            (n as isize + lag) as usize
        } else {
            lag as usize
        };
        out.push(fa[idx].re / n as f32);
    }
    out
}

/// Find where `other` lines up against `reference`. Both are mono samples
/// at `rate`. `max_shift_s` bounds the search.
pub fn find_offset(
    reference: &[f32],
    other: &[f32],
    rate: u32,
    max_shift_s: f64,
) -> Option<SyncResult> {
    let ra = onset_curve(reference, HOP);
    let rb = onset_curve(other, HOP);
    if ra.len() < 8 || rb.len() < 8 {
        return None;
    }
    let c = xcorr(&ra, &rb);
    let zero = rb.len() as isize - 1;
    let hop_s = HOP as f64 / rate as f64;
    let max_lag = (max_shift_s / hop_s).round() as isize;
    let mut best = (0isize, f32::MIN);
    for (i, &v) in c.iter().enumerate() {
        let lag = i as isize - zero;
        if lag.abs() <= max_lag && v > best.1 {
            best = (lag, v);
        }
    }
    if best.1 <= 0.0 {
        return None;
    }
    // Runner-up at least 50 ms away from the winner.
    let guard = (0.05 / hop_s).ceil() as isize;
    let mut second = 0f32;
    for (i, &v) in c.iter().enumerate() {
        let lag = i as isize - zero;
        if lag.abs() <= max_lag && (lag - best.0).abs() > guard && v > second {
            second = v;
        }
    }
    let ratio = if second > 0.0 { best.1 / second } else { 10.0 };
    // ratio 1.0 -> 0, ratio 3.0+ -> 1.
    let confidence = ((ratio as f64 - 1.0) / 2.0).clamp(0.0, 1.0);

    // Refine on the waveform's envelope within +-1 hop.
    let coarse = best.0 * HOP as isize;
    let refined = refine(reference, other, coarse, HOP as isize * 2);
    Some(SyncResult {
        offset_s: refined as f64 / rate as f64,
        confidence,
    })
}

/// Sample-accurate refinement around `lag` (in samples) using rectified,
/// lightly smoothed waveforms (robust to mics with opposite polarity).
fn refine(a: &[f32], b: &[f32], lag: isize, radius: isize) -> isize {
    let env = |s: &[f32]| -> Vec<f32> {
        let mut o = Vec::with_capacity(s.len());
        let mut y = 0f32;
        for &x in s {
            y = 0.7 * y + 0.3 * x.abs();
            o.push(y);
        }
        o
    };
    let (ea, eb) = (env(a), env(b));
    let mut best = (lag, f32::MIN);
    for l in (lag - radius)..=(lag + radius) {
        let mut sum = 0f32;
        for (n, &vb) in eb.iter().enumerate() {
            let ia = n as isize + l;
            if ia >= 0 && (ia as usize) < ea.len() {
                sum += ea[ia as usize] * vb;
            }
        }
        if sum > best.1 {
            best = (l, sum);
        }
    }
    best.0
}

/// Time of the tallest spike (likely the clapperboard), in seconds.
pub fn loudest_onset(samples: &[f32], rate: u32) -> Option<f64> {
    let o = onset_curve(samples, HOP);
    let (i, v) = o
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))?;
    if *v <= 0.0 {
        return None;
    }
    Some(i as f64 * HOP as f64 / rate as f64)
}

/// Decode a file's audio to mono f32 at `ANALYSIS_RATE` with GStreamer.
/// `stream` picks an audio stream for multi-track files (0 = first).
pub fn decode_mono(uri: &str, seconds: f64) -> Result<Vec<f32>, String> {
    use gst::prelude::*;
    let pipeline = gst::parse::launch(&format!(
        "uridecodebin uri=\"{uri}\" caps=\"audio/x-raw\" ! audioconvert ! audioresample ! \
         audio/x-raw,format=F32LE,channels=1,rate={ANALYSIS_RATE},layout=interleaved ! \
         appsink name=sink sync=false"
    ))
    .map_err(|e| e.to_string())?
    .downcast::<gst::Pipeline>()
    .map_err(|_| "not a pipeline".to_string())?;
    let sink = pipeline
        .by_name("sink")
        .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
        .ok_or("no appsink")?;
    pipeline
        .set_state(gst::State::Playing)
        .map_err(|e| format!("could not start decoding: {e}"))?;
    let max = (seconds * ANALYSIS_RATE as f64) as usize;
    let mut out: Vec<f32> = Vec::with_capacity(max);
    let bus = pipeline.bus().ok_or("no bus")?;
    while out.len() < max {
        if let Some(msg) = bus.pop() {
            match msg.view() {
                gst::MessageView::Error(e) => {
                    let _ = pipeline.set_state(gst::State::Null);
                    return Err(format!("{} ({:?})", e.error(), e.debug()));
                }
                gst::MessageView::Eos(_) => break,
                _ => {}
            }
        }
        match sink.try_pull_sample(gst::ClockTime::from_mseconds(200)) {
            Some(sample) => {
                if let Some(buf) = sample.buffer() {
                    if let Ok(map) = buf.map_readable() {
                        for ch in map.as_slice().chunks_exact(4) {
                            out.push(f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]));
                        }
                    }
                }
            }
            None => {
                if sink.is_eos() {
                    break;
                }
            }
        }
    }
    let _ = pipeline.set_state(gst::State::Null);
    out.truncate(max);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Room tone (pseudo-random noise) with claps (short bursts) at `claps` seconds.
    fn take(len_s: f64, claps: &[f64], seed: u32, gain: f32) -> Vec<f32> {
        let n = (len_s * ANALYSIS_RATE as f64) as usize;
        let mut s = seed;
        let mut v = vec![0f32; n];
        for x in v.iter_mut() {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            *x = ((s >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.01;
        }
        for &c in claps {
            let start = (c * ANALYSIS_RATE as f64) as usize;
            for k in 0..240 {
                if start + k < n {
                    s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                    let noise = (s >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
                    v[start + k] += noise * gain * (-(k as f32) / 40.0).exp();
                }
            }
        }
        v
    }

    #[test]
    fn finds_clap_offset() {
        // Camera hears the clap at 2.0 s, the recorder (started early) at 5.25 s.
        let cam = take(20.0, &[2.0, 11.0], 1, 1.5);
        let rec = take(25.0, &[5.25, 14.25], 7, 0.8);
        let r = find_offset(&cam, &rec, ANALYSIS_RATE, 30.0).unwrap();
        assert!((r.offset_s - (-3.25)).abs() < 0.002, "{r:?}");
        assert!(r.confidence >= CONFIDENT, "{r:?}");
    }

    #[test]
    fn finds_positive_offset() {
        // Recorder started late: clap at 1.0 s in recorder, 4.5 s in camera.
        let cam = take(15.0, &[4.5], 3, 1.0);
        let rec = take(10.0, &[1.0], 9, 1.0);
        let r = find_offset(&cam, &rec, ANALYSIS_RATE, 30.0).unwrap();
        assert!((r.offset_s - 3.5).abs() < 0.002, "{r:?}");
    }

    #[test]
    fn opposite_polarity_still_syncs() {
        let cam = take(12.0, &[3.0], 5, 1.0);
        let rec: Vec<f32> = take(12.0, &[4.0], 6, 1.0).iter().map(|x| -x).collect();
        let r = find_offset(&cam, &rec, ANALYSIS_RATE, 10.0).unwrap();
        assert!((r.offset_s + 1.0).abs() < 0.002, "{r:?}");
    }

    #[test]
    fn silence_has_low_confidence() {
        let cam = take(10.0, &[], 2, 0.0);
        let rec = take(10.0, &[], 4, 0.0);
        let r = find_offset(&cam, &rec, ANALYSIS_RATE, 5.0);
        assert!(r.map(|r| r.confidence < CONFIDENT).unwrap_or(true));
    }

    #[test]
    fn loudest_onset_finds_clap() {
        let s = take(8.0, &[6.0], 11, 2.0);
        let t = loudest_onset(&s, ANALYSIS_RATE).unwrap();
        assert!((t - 6.0).abs() < 0.01, "{t}");
    }
}
