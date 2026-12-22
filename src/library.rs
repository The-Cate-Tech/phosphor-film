// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Sounds and backgrounds to drop into a film. A small set is made by the
//! code below the first time it's wanted (nothing is downloaded and there is
//! no licence to worry about: use them anywhere, no credit needed). Your own
//! folders of music, effects and backgrounds sit next to it.

use std::path::{Path, PathBuf};

pub const SOUND_EXTS: &[&str] = &["wav", "flac", "mp3", "ogg", "opus", "m4a", "aac"];
pub const VIDEO_EXTS: &[&str] = &["mp4", "mov", "mkv", "webm", "m4v", "avi"];

pub fn dir() -> PathBuf {
    crate::engines::data_home().join("phosphor-film")
}

const RATE: f64 = 48000.0;

/// Fixed noise, so every machine makes the same files.
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f64 / u32::MAX as f64 * 2.0 - 1.0
    }
}

/// (name, seconds, voice). A voice is called for each sample time.
type Voice = Box<dyn FnMut(f64) -> f64>;

fn voices() -> Vec<(&'static str, f64, Voice)> {
    use std::f64::consts::TAU;
    let sin = |f: f64, t: f64| (TAU * f * t).sin();
    let swept = |cut: Box<dyn Fn(f64) -> f64>, amp: Box<dyn Fn(f64) -> f64>, seed: u32| -> Voice {
        let mut n = Noise(seed);
        let (mut lo, mut lo2) = (0.0, 0.0);
        Box::new(move |t| {
            let k = 1.0 - (-TAU * cut(t) / RATE).exp();
            lo += k * (n.next() - lo);
            lo2 += k * (lo - lo2);
            lo2 * amp(t) * 3.0
        })
    };
    let mut clap_noise = Noise(77);
    let mut click_noise = Noise(5);
    let mut static_noise = Noise(9001);
    let mut hold = 0.0;
    vec![
        (
            "Whoosh",
            0.7,
            swept(
                Box::new(|t| 300.0 + 5000.0 * (std::f64::consts::PI * (t / 0.7)).sin().powi(2)),
                Box::new(|t| (std::f64::consts::PI * (t / 0.7).min(1.0)).sin().powi(2)),
                11,
            ),
        ),
        (
            "Riser",
            2.0,
            swept(
                Box::new(|t| 200.0 + 7000.0 * (t / 2.0).powi(3)),
                Box::new(|t| (t / 2.0).powi(2) * ((2.0 - t) / 0.03).min(1.0)),
                12,
            ),
        ),
        (
            "Boom",
            1.6,
            Box::new(move |t| {
                // Pitch falls from 110 to 38 Hz.
                let ph = 38.0 * t + 72.0 * 0.09 * (1.0 - (-t / 0.09).exp());
                (TAU * ph).sin() * (-t * 2.6).exp() * (t / 0.004).min(1.0)
            }),
        ),
        (
            "Pop",
            0.12,
            Box::new(move |t| {
                let ph = 380.0 * t + 1500.0 * t * t * 4.0;
                (TAU * ph).sin() * (-t * 38.0).exp()
            }),
        ),
        (
            "Ding",
            1.8,
            Box::new(move |t| {
                (sin(1318.5, t)
                    + 0.5 * sin(2637.0, t) * (-t * 2.0).exp()
                    + 0.25 * sin(3951.0, t) * (-t * 5.0).exp())
                    * (-t * 2.8).exp()
                    * 0.6
            }),
        ),
        (
            "Wrong answer",
            0.7,
            Box::new(move |t| {
                let on = (0.0..0.25).contains(&t) || (0.32..0.7).contains(&t);
                let f = 146.8;
                let sq = (0..5)
                    .map(|k| sin(f * (2 * k + 1) as f64, t) / (2 * k + 1) as f64)
                    .sum::<f64>();
                if on {
                    sq * 0.6
                } else {
                    0.0
                }
            }),
        ),
        (
            "Clap",
            0.35,
            Box::new(move |t| {
                let e = [0.0, 0.011, 0.023]
                    .iter()
                    .filter(|s| t >= **s)
                    .map(|s| (-(t - s) * 260.0).exp())
                    .sum::<f64>()
                    + if t >= 0.023 {
                        0.5 * (-(t - 0.023) * 22.0).exp()
                    } else {
                        0.0
                    };
                clap_noise.next() * e * 0.7
            }),
        ),
        (
            "Click",
            0.05,
            Box::new(move |t| {
                (click_noise.next() * 0.5 + sin(2200.0, t)) * (-t * 260.0).exp() * 0.8
            }),
        ),
        (
            "Censor beep",
            1.0,
            Box::new(move |t| {
                sin(1000.0, t) * 0.5 * (t / 0.005).min((1.0 - t) / 0.005).clamp(0.0, 1.0)
            }),
        ),
        (
            "TV static",
            1.5,
            Box::new(move |t| {
                hold = 0.6 * hold + 0.4 * static_noise.next();
                hold * 0.5 * (0.85 + 0.15 * sin(59.94, t)) * ((1.5 - t) / 0.02).min(1.0)
            }),
        ),
    ]
}

fn wav(samples: &[f64]) -> Vec<u8> {
    let peak = samples.iter().fold(0.0f64, |m, v| m.max(v.abs())).max(1e-9);
    let gain = 0.8 / peak;
    let bytes = samples.len() as u32 * 2;
    let mut o = Vec::with_capacity(44 + bytes as usize);
    o.extend_from_slice(b"RIFF");
    o.extend_from_slice(&(36 + bytes).to_le_bytes());
    o.extend_from_slice(b"WAVEfmt ");
    o.extend_from_slice(&16u32.to_le_bytes());
    o.extend_from_slice(&1u16.to_le_bytes());
    o.extend_from_slice(&1u16.to_le_bytes());
    o.extend_from_slice(&(RATE as u32).to_le_bytes());
    o.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    o.extend_from_slice(&2u16.to_le_bytes());
    o.extend_from_slice(&16u16.to_le_bytes());
    o.extend_from_slice(b"data");
    o.extend_from_slice(&bytes.to_le_bytes());
    for s in samples {
        o.extend_from_slice(&((s * gain * 32767.0) as i16).to_le_bytes());
    }
    o
}

/// The built-in sound effects, made on first use.
pub fn basic_sounds(base: &Path) -> std::io::Result<Vec<PathBuf>> {
    let d = base.join("sounds");
    std::fs::create_dir_all(&d)?;
    let mut out = Vec::new();
    for (name, secs, mut f) in voices() {
        let p = d.join(format!("{name}.wav"));
        if !p.exists() {
            let n = (secs * RATE) as usize;
            let mut s: Vec<f64> = (0..n).map(|i| f(i as f64 / RATE)).collect();
            // No click at the end.
            let tail = 240.min(n);
            for (i, v) in s[n - tail..].iter_mut().enumerate() {
                *v *= 1.0 - i as f64 / tail as f64;
            }
            std::fs::write(&p, wav(&s))?;
        }
        out.push(p);
    }
    Ok(out)
}

pub const BG_W: usize = 1920;
pub const BG_H: usize = 1080;

type Paint = fn(f64, f64) -> [f64; 3];

/// The built-in backgrounds: (name, colour at x, y in 0..=1).
pub const BACKGROUNDS: &[(&str, Paint)] = &[
    ("Phosphor grid", |x, y| {
        // A horizon with a grid running towards you.
        let horizon = 0.55;
        if y < horizon {
            let g = (y / horizon).powi(3);
            return [0.01 + 0.02 * g, 0.03 + 0.16 * g, 0.03 + 0.07 * g];
        }
        let z = 0.12 / (y - horizon + 0.012);
        let u = (x - 0.5) * z * 6.0;
        let near = |v: f64, w: f64| {
            let d = (v - v.round()).abs();
            (1.0 - d / w).clamp(0.0, 1.0)
        };
        let line = near(u, 0.02 + 0.012 * z).max(near(z * 3.0, 0.03 + 0.02 * z));
        let fog = (1.0 / (1.0 + z * 0.35)).clamp(0.0, 1.0);
        let v = line * fog;
        [0.01 + 0.25 * v, 0.04 + 0.95 * v, 0.04 + 0.42 * v]
    }),
    ("Night studio", |x, y| {
        let d = ((x - 0.5).powi(2) * 1.6 + (y - 0.42).powi(2) * 2.4).sqrt();
        let v = (1.0 - d * 1.35).clamp(0.0, 1.0).powi(2);
        [0.03 + 0.17 * v, 0.035 + 0.2 * v, 0.05 + 0.3 * v]
    }),
    ("Warm wall", |x, y| {
        let d = ((x - 0.3).powi(2) + (y - 0.3).powi(2)).sqrt();
        let v = (1.0 - d * 0.75).clamp(0.0, 1.0);
        [0.2 + 0.62 * v, 0.12 + 0.44 * v, 0.08 + 0.26 * v]
    }),
    ("Clean white", |x, y| {
        let d = ((x - 0.5).powi(2) + (y - 0.45).powi(2)).sqrt();
        let v = 0.97 - 0.18 * d * d * 2.0;
        [v, v, v + 0.01]
    }),
    ("Stars", |x, y| {
        let (cx, cy) = ((x * 160.0) as u32, (y * 90.0) as u32);
        let mut h = cx
            .wrapping_mul(374_761_393)
            .wrapping_add(cy.wrapping_mul(668_265_263));
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        h ^= h >> 16;
        let base = 0.02 + 0.05 * y;
        if h % 23 != 0 {
            return [base * 0.5, base * 0.6, base * 1.4];
        }
        let (sx, sy) = (
            0.2 + 0.6 * ((h >> 8) & 255) as f64 / 255.0,
            0.2 + 0.6 * ((h >> 16) & 255) as f64 / 255.0,
        );
        let d = ((x * 160.0).fract() - sx).hypot((y * 90.0).fract() - sy);
        let mag = 0.35 + 0.65 * ((h >> 24) & 255) as f64 / 255.0;
        let v = (1.0 - d * 6.0).clamp(0.0, 1.0) * mag;
        [base * 0.5 + v, base * 0.6 + v, base * 1.4 + v]
    }),
];

/// One built-in background as RGB bytes, faintly dithered against banding.
pub fn paint_background(i: usize, w: usize, h: usize) -> Vec<u8> {
    use rayon::prelude::*;
    let f = BACKGROUNDS[i].1;
    let mut rgb = vec![0u8; w * h * 3];
    rgb.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        let mut n = Noise(0x9E37_79B9 ^ (y as u32 + 1).wrapping_mul(2_654_435_761));
        for x in 0..w {
            let c = f(x as f64 / w as f64, y as f64 / h as f64);
            let d = n.next() * 0.6;
            for k in 0..3 {
                row[x * 3 + k] = (c[k].clamp(0.0, 1.0) * 255.0 + d).round().clamp(0.0, 255.0) as u8;
            }
        }
    });
    rgb
}

/// Files with one of `exts` in a folder and its direct subfolders, by name.
pub fn files_in(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    let ok = |p: &Path| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| exts.contains(&e.to_ascii_lowercase().as_str()))
    };
    let mut v = Vec::new();
    let read = |d: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(d)
            .map(|r| r.flatten().map(|e| e.path()).collect())
            .unwrap_or_default()
    };
    for p in read(dir) {
        if p.is_dir() {
            v.extend(read(&p).into_iter().filter(|p| p.is_file() && ok(p)));
        } else if ok(&p) {
            v.push(p);
        }
    }
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v.truncate(2000);
    v
}

pub fn nice_name(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().replace('_', " "))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_loud_clean_and_the_same_every_time() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let fa = basic_sounds(a.path()).unwrap();
        let fb = basic_sounds(b.path()).unwrap();
        assert_eq!(fa.len(), 10);
        for (x, y) in fa.iter().zip(&fb) {
            let d = std::fs::read(x).unwrap();
            assert_eq!(d, std::fs::read(y).unwrap(), "{x:?}");
            let s: Vec<i16> = d[44..]
                .chunks(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect();
            let peak = s.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!((25000..=27000).contains(&peak), "{x:?} {peak}");
            assert!(s.last().unwrap().abs() < 400, "{x:?} ends with a click");
            let mean = s.iter().map(|v| *v as f64).sum::<f64>() / s.len() as f64;
            assert!(mean.abs() < 900.0, "{x:?} {mean}");
        }
        assert_eq!(files_in(a.path(), SOUND_EXTS).len(), 10);
    }

    #[test]
    fn backgrounds_have_something_in_them() {
        for i in 0..BACKGROUNDS.len() {
            let p = paint_background(i, 192, 108);
            let (lo, hi) = p.iter().fold((255, 0), |(l, h), v| (l.min(*v), h.max(*v)));
            assert!(hi - lo > 25, "{} {lo}..{hi}", BACKGROUNDS[i].0);
        }
    }
}
