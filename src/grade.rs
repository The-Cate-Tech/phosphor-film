// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The beginner grade: LUT, white balance, brightness, shadows, highlights.
//!
//! Order of operations (see docs/DECISIONS.md D9):
//!   0. Camera look (V-Log and friends to normal colours, `camera.rs`)
//!   1. LUT (e.g. Panasonic V-Log -> V-709), mixed by `lut_strength`
//!   2. White balance (temperature, tint) as luminance-preserving RGB gains
//!   3. Brightness, in stops, applied in linear light
//!   4. Shadows and highlights, luma-weighted lifts/pulls
//!
//! `apply` is the math. `bake` runs it over a 3D lattice so the GPU shader
//! (`FRAGMENT`) and the CPU element only ever do one table lookup.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GradeParams {
    /// What the camera recorded: normal video or a flat log picture.
    pub camera: crate::camera::Camera,
    /// Path of a .cube/.lut file, if any.
    pub lut: Option<String>,
    /// 0.0..=1.0, how much of the LUT result to use.
    pub lut_strength: f32,
    /// -100..=100. Negative = cooler (bluer), positive = warmer.
    pub temperature: f32,
    /// -100..=100. Negative = greener, positive = more magenta.
    pub tint: f32,
    /// -3.0..=3.0 stops.
    pub brightness: f32,
    /// -100..=100. Positive lifts the darks.
    pub shadows: f32,
    /// -100..=100. Negative pulls the brights down.
    pub highlights: f32,
    /// -100..=100.
    pub contrast: f32,
    /// -100..=100. -100 is black and white.
    pub saturation: f32,
    pub style: Style,
    /// 0.0..=1.0
    pub style_amount: f32,
    pub key: Option<ChromaKey>,
}

/// One-click looks. All are functions of the pixel's colour alone, so they
/// ride along in the same baked table as the grade.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    None,
    BlackWhite,
    Sepia,
    Vintage,
    Cinema,
    Cold,
}

impl Style {
    pub const ALL: [Style; 6] = [
        Style::None,
        Style::BlackWhite,
        Style::Sepia,
        Style::Vintage,
        Style::Cinema,
        Style::Cold,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Style::None => "None",
            Style::BlackWhite => "Black and white",
            Style::Sepia => "Sepia",
            Style::Vintage => "Vintage film",
            Style::Cinema => "Cinema (teal and orange)",
            Style::Cold => "Cold night",
        }
    }
    fn paint(self, c: [f32; 3], y: f32) -> [f32; 3] {
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        match self {
            Style::None => c,
            Style::BlackWhite => [y; 3],
            Style::Sepia => [y * 1.07 + 0.02, y * 0.89, y * 0.68],
            Style::Vintage => {
                // Faded: lifted blacks, softer whites, warm mids.
                let f = |v: f32, lo: f32, hi: f32| lo + mix(y, v, 0.7) * (hi - lo);
                [
                    f(c[0], 0.08, 0.98),
                    f(c[1], 0.06, 0.93),
                    f(c[2], 0.10, 0.80),
                ]
            }
            Style::Cinema => {
                let s = (1.0 - y) * 0.10;
                let h = y * 0.08;
                [c[0] - s + h, c[1] + s * 0.25 + h * 0.3, c[2] + s - h]
            }
            Style::Cold => [
                mix(y, c[0], 0.7) * 0.82,
                mix(y, c[1], 0.7) * 0.95,
                mix(y, c[2], 0.7) * 1.10,
            ],
        }
    }
}

/// Green (or blue) screen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChromaKey {
    /// 0xRRGGBB of the screen.
    pub color: u32,
    /// 0..=100: how much counts as "screen".
    pub strength: f32,
    /// 0..=100: how gradual the edge is (hair, motion blur).
    pub softness: f32,
    /// 0..=100: take the screen's tint off the person.
    pub spill: f32,
}

impl Default for ChromaKey {
    fn default() -> Self {
        ChromaKey {
            color: 0x00B140,
            strength: 50.0,
            softness: 30.0,
            spill: 70.0,
        }
    }
}

impl ChromaKey {
    /// Opacity of a pixel, and the pixel with the screen's tint removed.
    pub fn apply(&self, c: [f32; 3]) -> ([f32; 3], f32) {
        let chroma = |c: [f32; 3]| {
            let y = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
            (y, (c[2] - y) * 0.564, (c[0] - y) * 0.713)
        };
        let k = [
            ((self.color >> 16) & 255) as f32 / 255.0,
            ((self.color >> 8) & 255) as f32 / 255.0,
            (self.color & 255) as f32 / 255.0,
        ];
        let (_, kb, kr) = chroma(k);
        let kl = (kb * kb + kr * kr).sqrt();
        if kl < 0.03 {
            return (c, 1.0); // grey can't be keyed by colour
        }
        let (y, b, r) = chroma(c);
        let along = (b * kb + r * kr) / kl;
        let across = ((b * kr - r * kb) / kl).abs();
        // How screen-like: strong in the screen's own hue, not merely near it.
        let like = (along - across * 0.8) / kl;
        let lo = 0.62 - 0.0056 * self.strength.clamp(0.0, 100.0);
        let hi = lo + 0.04 + 0.004 * self.softness.clamp(0.0, 100.0);
        let t = ((like - lo) / (hi - lo)).clamp(0.0, 1.0);
        let alpha = 1.0 - t * t * (3.0 - 2.0 * t);
        let take = (along - across * 0.4).max(0.0) * (self.spill / 100.0).clamp(0.0, 1.0);
        let (b, r) = (b - kb / kl * take, r - kr / kl * take);
        let red = y + r / 0.713;
        let blue = y + b / 0.564;
        let green = (y - 0.299 * red - 0.114 * blue) / 0.587;
        (
            [
                red.clamp(0.0, 1.0),
                green.clamp(0.0, 1.0),
                blue.clamp(0.0, 1.0),
            ],
            alpha,
        )
    }

    /// Find the screen colour in a frame (RGB bytes): the most common vivid
    /// green or blue. None when there isn't one.
    pub fn detect(rgb: &[u8]) -> Option<u32> {
        let mut bins = std::collections::HashMap::<u32, (u32, [u64; 3])>::new();
        let n = rgb.len() / 3;
        for p in rgb.chunks_exact(3) {
            let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
            let green = g > 50 && g - r.max(b) > 25;
            let blue = b > 60 && b - r.max(g) > 35;
            if green || blue {
                let e = bins
                    .entry((r as u32 >> 5) << 10 | (g as u32 >> 5) << 5 | b as u32 >> 5)
                    .or_default();
                e.0 += 1;
                for i in 0..3 {
                    e.1[i] += p[i] as u64;
                }
            }
        }
        let total: u32 = bins.values().map(|v| v.0).sum();
        if (total as usize) < n / 12 {
            return None;
        }
        let (c, s) = bins.into_values().max_by_key(|v| v.0)?;
        let a = s.map(|v| (v / c as u64) as u32);
        Some(a[0] << 16 | a[1] << 8 | a[2])
    }
}

impl Default for GradeParams {
    fn default() -> Self {
        GradeParams {
            camera: Default::default(),
            lut: None,
            lut_strength: 1.0,
            temperature: 0.0,
            tint: 0.0,
            brightness: 0.0,
            shadows: 0.0,
            highlights: 0.0,
            contrast: 0.0,
            saturation: 0.0,
            style: Style::None,
            style_amount: 1.0,
            key: None,
        }
    }
}

impl GradeParams {
    pub fn is_neutral(&self) -> bool {
        self.lut.is_none()
            && self.camera == crate::camera::Camera::Normal
            && self.temperature == 0.0
            && self.tint == 0.0
            && self.brightness == 0.0
            && self.shadows == 0.0
            && self.highlights == 0.0
            && self.contrast == 0.0
            && self.saturation == 0.0
            && self.style == Style::None
            && self.key.is_none()
    }

    /// Clamp every field into its documented range.
    pub fn clamped(mut self) -> Self {
        self.lut_strength = self.lut_strength.clamp(0.0, 1.0);
        self.temperature = self.temperature.clamp(-100.0, 100.0);
        self.tint = self.tint.clamp(-100.0, 100.0);
        self.brightness = self.brightness.clamp(-3.0, 3.0);
        self.shadows = self.shadows.clamp(-100.0, 100.0);
        self.highlights = self.highlights.clamp(-100.0, 100.0);
        self.contrast = self.contrast.clamp(-100.0, 100.0);
        self.saturation = self.saturation.clamp(-100.0, 100.0);
        self.style_amount = self.style_amount.clamp(0.0, 1.0);
        self
    }

    /// White-balance gains, normalised so mid-grey keeps its brightness.
    pub fn wb_gains(&self) -> [f32; 3] {
        let t = self.temperature / 100.0;
        let n = self.tint / 100.0;
        let g = [1.0 + 0.25 * t, 1.0 - 0.25 * n, 1.0 - 0.25 * t];
        let y = 0.2126 * g[0] + 0.7152 * g[1] + 0.0722 * g[2];
        [g[0] / y, g[1] / y, g[2] / y]
    }
}

const GAMMA: f32 = 2.2;

/// Grade one pixel (display-referred 0..1). `lut` is already loaded.
pub fn apply(p: &GradeParams, lut: Option<&crate::lut::Lut3d>, rgb: [f32; 3]) -> [f32; 3] {
    let mut c = p.camera.develop(rgb);
    if let Some(l) = lut {
        let o = l.apply(c);
        let s = p.lut_strength;
        for i in 0..3 {
            c[i] = c[i] * (1.0 - s) + o[i] * s;
        }
    }
    let g = p.wb_gains();
    let ev = 2f32.powf(p.brightness);
    for i in 0..3 {
        let lin = c[i].max(0.0).powf(GAMMA) * g[i] * ev;
        c[i] = lin.max(0.0).powf(1.0 / GAMMA);
    }
    let y = (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).clamp(0.0, 1.0);
    let ws = (1.0 - y).powi(3);
    let wh = y.powi(3);
    let delta = 0.4 * (p.shadows / 100.0) * ws + 0.4 * (p.highlights / 100.0) * wh;
    for v in c.iter_mut() {
        *v = (*v + delta).clamp(0.0, 1.0);
    }
    if p.contrast != 0.0 {
        let k = if p.contrast > 0.0 {
            1.0 + p.contrast / 100.0
        } else {
            1.0 + p.contrast / 200.0
        };
        for v in c.iter_mut() {
            *v = ((*v - 0.435) * k + 0.435).clamp(0.0, 1.0);
        }
    }
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    if p.saturation != 0.0 {
        let y = luma(c);
        let k = 1.0 + p.saturation / 100.0;
        for v in c.iter_mut() {
            *v = (y + (*v - y) * k).clamp(0.0, 1.0);
        }
    }
    if p.style != Style::None {
        let s = p.style.paint(c, luma(c));
        for i in 0..3 {
            c[i] = (c[i] + (s[i] - c[i]) * p.style_amount).clamp(0.0, 1.0);
        }
    }
    c
}

/// `apply`, plus the green screen: returns colour and opacity.
pub fn apply_rgba(
    p: &GradeParams,
    lut: Option<&crate::lut::Lut3d>,
    rgb: [f32; 3],
) -> ([f32; 3], f32) {
    // The key reads the camera's own colours, before any LUT or look.
    let (c, a) = p.key.map(|k| k.apply(rgb)).unwrap_or((rgb, 1.0));
    (apply(p, lut, c), a)
}

/// Bake the whole grade (LUT + white balance + brightness + shadows +
/// highlights) into one 3D table. Every step is a function of the input
/// colour alone, so one table lookup per pixel reproduces it exactly at the
/// lattice points and to within interpolation error between them. The GPU
/// and CPU elements both just sample this table: one implementation of the
/// math, two ways to run it (docs/DECISIONS.md D10).
pub fn bake(p: &GradeParams, lut: Option<&crate::lut::Lut3d>, size: usize) -> crate::lut::Lut3d {
    let mut t = crate::lut::Lut3d::identity(size);
    let mut alpha = Vec::with_capacity(if p.key.is_some() { t.data.len() } else { 0 });
    for v in t.data.iter_mut() {
        let (c, a) = apply_rgba(p, lut, *v);
        *v = c;
        if p.key.is_some() {
            alpha.push(a);
        }
    }
    t.alpha = p.key.map(|_| alpha);
    t.title = "baked grade".into();
    t
}

/// Fragment shader: one trilinear lookup in the baked table, stored as a 2D
/// atlas (see `Lut3d::atlas_rgba`). GLSL 1.00 style; GstGL rewrites it for
/// the GL version in use, like its own default shaders.
pub const FRAGMENT: &str = r#"
#ifdef GL_ES
precision highp float;
#endif
varying vec2 v_texcoord;
uniform sampler2D tex;
uniform sampler2D lut;
uniform float lut_size;

vec4 tap(float r, float g, float b) {
    float n = lut_size;
    return texture2D(lut, vec2((b * n + r + 0.5) / (n * n), (g + 0.5) / n));
}

void main() {
    vec4 src = texture2D(tex, v_texcoord);
    float n = lut_size;
    vec3 p = clamp(src.rgb, 0.0, 1.0) * (n - 1.0);
    vec3 i0 = min(floor(p), vec3(n - 2.0));
    vec3 t = p - i0;
    vec4 x00 = mix(tap(i0.r, i0.g, i0.b),             tap(i0.r + 1.0, i0.g, i0.b),             t.r);
    vec4 x10 = mix(tap(i0.r, i0.g + 1.0, i0.b),       tap(i0.r + 1.0, i0.g + 1.0, i0.b),       t.r);
    vec4 x01 = mix(tap(i0.r, i0.g, i0.b + 1.0),       tap(i0.r + 1.0, i0.g, i0.b + 1.0),       t.r);
    vec4 x11 = mix(tap(i0.r, i0.g + 1.0, i0.b + 1.0), tap(i0.r + 1.0, i0.g + 1.0, i0.b + 1.0), t.r);
    vec4 o = mix(mix(x00, x10, t.g), mix(x01, x11, t.g), t.b);
    gl_FragColor = vec4(o.rgb, src.a * o.a);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_is_identity() {
        let p = GradeParams::default();
        for v in [[0.0, 0.0, 0.0], [0.5, 0.25, 0.75], [1.0, 1.0, 1.0]] {
            let o = apply(&p, None, v);
            for i in 0..3 {
                assert!((o[i] - v[i]).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn warmer_is_redder() {
        let p = GradeParams {
            temperature: 60.0,
            ..Default::default()
        };
        let o = apply(&p, None, [0.5, 0.5, 0.5]);
        assert!(o[0] > 0.5 && o[2] < 0.5);
    }

    #[test]
    fn wb_keeps_grey_luma() {
        let p = GradeParams {
            temperature: -80.0,
            tint: 40.0,
            ..Default::default()
        };
        let g = p.wb_gains();
        let y = 0.2126 * g[0] + 0.7152 * g[1] + 0.0722 * g[2];
        assert!((y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn one_stop_brighter_doubles_linear() {
        let p = GradeParams {
            brightness: 1.0,
            ..Default::default()
        };
        let o = apply(&p, None, [0.4, 0.4, 0.4]);
        let lin_in = 0.4f32.powf(2.2);
        let lin_out = o[0].powf(2.2);
        assert!((lin_out / lin_in - 2.0).abs() < 1e-3);
    }

    #[test]
    fn shadows_lift_darks_more_than_brights() {
        let p = GradeParams {
            shadows: 100.0,
            ..Default::default()
        };
        let dark = apply(&p, None, [0.1; 3])[0] - 0.1;
        let bright = apply(&p, None, [0.9; 3])[0] - 0.9;
        assert!(dark > 0.2 && bright < 0.01);
    }

    #[test]
    fn highlights_pull_brights() {
        let p = GradeParams {
            highlights: -100.0,
            ..Default::default()
        };
        let o = apply(&p, None, [0.95; 3]);
        assert!(o[0] < 0.7);
    }

    #[test]
    fn baked_table_matches_direct_math() {
        let p = GradeParams {
            temperature: 30.0,
            brightness: 0.5,
            shadows: 25.0,
            highlights: -40.0,
            ..Default::default()
        };
        let t = bake(&p, None, 65);
        for v in [
            [0.2, 0.4, 0.6],
            [0.9, 0.1, 0.5],
            [0.05, 0.05, 0.05],
            [0.7, 0.7, 0.72],
        ] {
            let a = apply(&p, None, v);
            let b = t.apply(v);
            for i in 0..3 {
                assert!((a[i] - b[i]).abs() < 0.004, "{v:?}: {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn green_screen_cuts_the_screen_and_keeps_people() {
        let k = ChromaKey::default();
        let rgb = |v: u32| {
            [
                (v >> 16 & 255) as f32 / 255.0,
                (v >> 8 & 255) as f32 / 255.0,
                (v & 255) as f32 / 255.0,
            ]
        };
        // The screen itself, lit brighter, darker and in soft shadow.
        for c in [0x00B140, 0x20C858, 0x009035, 0x107838] {
            assert!(k.apply(rgb(c)).1 < 0.05, "{c:06x}: {}", k.apply(rgb(c)).1);
        }
        // Skin tones, white, black, grey, red, navy, denim, blond, olive drab.
        for c in [
            0xE0AC69, 0x8D5524, 0xFFDBAC, 0x3B2219, 0xFFFFFF, 0x000000, 0x808080, 0xC02020,
            0x1F2A60, 0x4A6A8A, 0xD8C078, 0x6B6B47,
        ] {
            assert!(k.apply(rgb(c)).1 > 0.95, "{c:06x}: {}", k.apply(rgb(c)).1);
        }
        // Green bounce on skin is taken off, brightness roughly kept.
        let (o, _) = k.apply(rgb(0xB0B070));
        assert!(o[1] - o[0] <= 0.02);
    }

    #[test]
    fn finds_the_screen_colour() {
        let mut f = Vec::new();
        for i in 0..1000 {
            f.extend_from_slice(if i % 3 == 0 {
                &[200, 150, 120]
            } else {
                &[30, 170, 70]
            });
        }
        assert_eq!(ChromaKey::detect(&f), Some(0x1EAA46));
        assert_eq!(ChromaKey::detect(&[120; 3000]), None);
    }

    #[test]
    fn styles() {
        let bw = GradeParams {
            style: Style::BlackWhite,
            ..Default::default()
        };
        let o = apply(&bw, None, [0.8, 0.2, 0.4]);
        assert!((o[0] - o[1]).abs() < 1e-5 && (o[1] - o[2]).abs() < 1e-5);
        for s in Style::ALL {
            let p = GradeParams {
                style: s,
                ..Default::default()
            };
            for v in apply(&p, None, [1.0, 0.0, 0.5]) {
                assert!((0.0..=1.0).contains(&v));
            }
        }
    }

    #[test]
    fn clamp_ranges() {
        let p = GradeParams {
            brightness: 9.0,
            shadows: -500.0,
            ..Default::default()
        }
        .clamped();
        assert_eq!(p.brightness, 3.0);
        assert_eq!(p.shadows, -100.0);
    }
}
