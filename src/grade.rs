// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The beginner grade: LUT, white balance, brightness, shadows, highlights.
//!
//! Order of operations (see docs/DECISIONS.md D9):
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
}

impl Default for GradeParams {
    fn default() -> Self {
        GradeParams {
            lut: None,
            lut_strength: 1.0,
            temperature: 0.0,
            tint: 0.0,
            brightness: 0.0,
            shadows: 0.0,
            highlights: 0.0,
        }
    }
}

impl GradeParams {
    pub fn is_neutral(&self) -> bool {
        self.lut.is_none()
            && self.temperature == 0.0
            && self.tint == 0.0
            && self.brightness == 0.0
            && self.shadows == 0.0
            && self.highlights == 0.0
    }

    /// Clamp every field into its documented range.
    pub fn clamped(mut self) -> Self {
        self.lut_strength = self.lut_strength.clamp(0.0, 1.0);
        self.temperature = self.temperature.clamp(-100.0, 100.0);
        self.tint = self.tint.clamp(-100.0, 100.0);
        self.brightness = self.brightness.clamp(-3.0, 3.0);
        self.shadows = self.shadows.clamp(-100.0, 100.0);
        self.highlights = self.highlights.clamp(-100.0, 100.0);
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
    let mut c = rgb;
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
    c
}

/// Bake the whole grade (LUT + white balance + brightness + shadows +
/// highlights) into one 3D table. Every step is a function of the input
/// colour alone, so one table lookup per pixel reproduces it exactly at the
/// lattice points and to within interpolation error between them. The GPU
/// and CPU elements both just sample this table: one implementation of the
/// math, two ways to run it (docs/DECISIONS.md D10).
pub fn bake(p: &GradeParams, lut: Option<&crate::lut::Lut3d>, size: usize) -> crate::lut::Lut3d {
    let mut t = crate::lut::Lut3d::identity(size);
    for v in t.data.iter_mut() {
        *v = apply(p, lut, *v);
    }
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

vec3 tap(float r, float g, float b) {
    float n = lut_size;
    return texture2D(lut, vec2((b * n + r + 0.5) / (n * n), (g + 0.5) / n)).rgb;
}

void main() {
    vec4 src = texture2D(tex, v_texcoord);
    float n = lut_size;
    vec3 p = clamp(src.rgb, 0.0, 1.0) * (n - 1.0);
    vec3 i0 = min(floor(p), vec3(n - 2.0));
    vec3 t = p - i0;
    vec3 x00 = mix(tap(i0.r, i0.g, i0.b),             tap(i0.r + 1.0, i0.g, i0.b),             t.r);
    vec3 x10 = mix(tap(i0.r, i0.g + 1.0, i0.b),       tap(i0.r + 1.0, i0.g + 1.0, i0.b),       t.r);
    vec3 x01 = mix(tap(i0.r, i0.g, i0.b + 1.0),       tap(i0.r + 1.0, i0.g, i0.b + 1.0),       t.r);
    vec3 x11 = mix(tap(i0.r, i0.g + 1.0, i0.b + 1.0), tap(i0.r + 1.0, i0.g + 1.0, i0.b + 1.0), t.r);
    gl_FragColor = vec4(mix(mix(x00, x10, t.g), mix(x01, x11, t.g), t.b), src.a);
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
