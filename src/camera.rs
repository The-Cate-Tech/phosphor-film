// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2027 Dennis Walter Godowsky
//! Camera looks: turn a flat "log" recording into normal colours without a
//! LUT file. The curves and colour primaries are the makers' published
//! ones; the matrices are worked out from the primaries here, and the last
//! step (how bright scenes roll off into white) is Film's own, so this is a
//! neutral starting point and not any maker's look (docs/DECISIONS.md D54).

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Camera {
    /// Ordinary video: nothing to do.
    #[default]
    Normal,
    /// Panasonic V-Log in V-Gamut (Lumix S5II and others).
    VLog,
    /// Hybrid log-gamma in Rec.2020 (Lumix, Sony, phones).
    Hlg,
    /// Sony S-Log3 in S-Gamut3.Cine.
    SLog3,
}

impl Camera {
    pub const ALL: [Camera; 4] = [Camera::Normal, Camera::VLog, Camera::Hlg, Camera::SLog3];

    pub fn label(self) -> &'static str {
        match self {
            Camera::Normal => "Normal colours",
            Camera::VLog => "V-Log (Lumix)",
            Camera::Hlg => "HLG",
            Camera::SLog3 => "S-Log3 (Sony)",
        }
    }

    /// From the recorded value (0..1) to scene light, where 0.18 is a grey card.
    pub fn to_light(self, v: f32) -> f32 {
        match self {
            Camera::Normal => v,
            Camera::VLog => {
                if v < 0.181 {
                    (v - 0.125) / 5.6
                } else {
                    10f32.powf((v - 0.598206) / 0.241514) - 0.00873
                }
            }
            Camera::Hlg => {
                let e = if v <= 0.5 {
                    v * v / 3.0
                } else {
                    (((v - 0.559_910_7) / 0.178_832_77).exp() + 0.284_668_92) / 12.0
                };
                // HLG puts a grey card near 0.048; bring it to 0.18.
                e * 3.75
            }
            Camera::SLog3 => {
                let c = v * 1023.0;
                if c >= 171.2103 {
                    10f32.powf((c - 420.0) / 261.5) * 0.19 - 0.01
                } else {
                    (c - 95.0) * 0.01125 / (171.2103 - 95.0)
                }
            }
        }
    }

    /// Red, green and blue corners of the camera's colour space (CIE x, y).
    fn primaries(self) -> [[f64; 2]; 3] {
        match self {
            Camera::Normal => REC709,
            Camera::VLog => [[0.730, 0.280], [0.165, 0.840], [0.100, -0.030]],
            Camera::Hlg => [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]],
            Camera::SLog3 => [[0.766, 0.275], [0.225, 0.800], [0.089, -0.087]],
        }
    }

    fn matrix(self) -> &'static [[f32; 3]; 3] {
        static M: OnceLock<[[[f32; 3]; 3]; 4]> = OnceLock::new();
        let all = M.get_or_init(|| Camera::ALL.map(|c| to_rec709(c.primaries())));
        &all[Camera::ALL.iter().position(|c| *c == self).unwrap_or(0)]
    }

    /// The recorded colour as a normal picture's colour (both 0..1).
    pub fn develop(self, c: [f32; 3]) -> [f32; 3] {
        if self == Camera::Normal {
            return c;
        }
        let l = c.map(|v| self.to_light(v).max(0.0));
        let m = self.matrix();
        std::array::from_fn(|i| {
            let v = (m[i][0] * l[0] + m[i][1] * l[1] + m[i][2] * l[2]).max(0.0);
            tone(v).powf(1.0 / 2.2)
        })
    }
}

const REC709: [[f64; 2]; 3] = [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060]];
const D65: [f64; 2] = [0.3127, 0.3290];

/// Scene light to screen light: a little brighter, and bright things roll
/// off gently into white six stops above a grey card instead of clipping.
fn tone(x: f32) -> f32 {
    const WHITE: f32 = 12.0;
    let x = x * 1.2;
    (x * (1.0 + x / (WHITE * WHITE)) / (1.0 + x)).min(1.0)
}

type M3 = [[f64; 3]; 3];

fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

fn inverse(m: &M3) -> M3 {
    let c = |i: usize, j: usize| {
        let (a, b) = ((i + 1) % 3, (i + 2) % 3);
        let (x, y) = ((j + 1) % 3, (j + 2) % 3);
        m[a][x] * m[b][y] - m[a][y] * m[b][x]
    };
    let det: f64 = (0..3).map(|j| m[0][j] * c(0, j)).sum();
    std::array::from_fn(|i| std::array::from_fn(|j| c(j, i) / det))
}

/// RGB in a colour space to CIE XYZ, white at D65.
fn to_xyz(p: [[f64; 2]; 3]) -> M3 {
    let xyz = |[x, y]: [f64; 2]| [x / y, 1.0, (1.0 - x - y) / y];
    let cols = p.map(xyz);
    let m: M3 = std::array::from_fn(|i| std::array::from_fn(|j| cols[j][i]));
    let inv = inverse(&m);
    let w = xyz(D65);
    let s: [f64; 3] = std::array::from_fn(|i| (0..3).map(|k| inv[i][k] * w[k]).sum());
    std::array::from_fn(|i| std::array::from_fn(|j| m[i][j] * s[j]))
}

fn to_rec709(p: [[f64; 2]; 3]) -> [[f32; 3]; 3] {
    let m = mul(&inverse(&to_xyz(REC709)), &to_xyz(p));
    m.map(|r| r.map(|v| v as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grey_card_is_where_each_maker_says() {
        // Panasonic: 42% for V-Log. Sony: 41% for S-Log3.
        for (c, at) in [(Camera::VLog, 0.4233), (Camera::SLog3, 0.4106)] {
            assert!((c.to_light(at) - 0.18).abs() < 0.002, "{c:?}");
        }
        // Black: V-Log 0.125 (its code 128 of 1023), S-Log3 code 95.
        assert!(Camera::VLog.to_light(0.125).abs() < 1e-6);
        assert!(Camera::SLog3.to_light(95.0 / 1023.0).abs() < 1e-6);
        // Both halves of each curve meet.
        for c in [Camera::VLog, Camera::Hlg, Camera::SLog3] {
            for at in [0.181f32, 0.5, 171.2103 / 1023.0] {
                let (a, b) = (c.to_light(at - 1e-4), c.to_light(at + 1e-4));
                assert!((a - b).abs() < 0.002, "{c:?} at {at}: {a} {b}");
            }
        }
    }

    #[test]
    fn the_matrix_panasonic_publishes() {
        // V-Gamut to Rec.709, from the V-Log/V-Gamut reference manual.
        let want = [
            [1.806576, -0.695697, -0.110879],
            [-0.170090, 1.305955, -0.135865],
            [-0.025206, -0.154468, 1.179674],
        ];
        let got = Camera::VLog.matrix();
        for i in 0..3 {
            for j in 0..3 {
                assert!((got[i][j] - want[i][j]).abs() < 0.002, "{got:?}");
            }
        }
        // Normal colours stay as they are.
        let id = Camera::Normal.matrix();
        assert!((id[0][0] - 1.0).abs() < 1e-5 && id[0][1].abs() < 1e-5);
    }

    #[test]
    fn a_flat_picture_becomes_a_normal_one() {
        for c in [Camera::VLog, Camera::Hlg, Camera::SLog3] {
            // Greys stay grey, and get brighter as the recording does.
            let mut last = -1.0;
            for i in 0..=20 {
                let v = i as f32 / 20.0;
                let o = c.develop([v, v, v]);
                assert!((o[0] - o[1]).abs() < 0.003 && (o[1] - o[2]).abs() < 0.003);
                assert!(o[0] >= last && (0.0..=1.0).contains(&o[0]), "{c:?} {v}");
                last = o[0];
            }
        }
        // A grey card lands in the middle, black at black, the top near white.
        let mid = Camera::VLog.develop([0.4233; 3])[0];
        assert!((0.40..0.50).contains(&mid), "{mid}");
        assert!(Camera::VLog.develop([0.125; 3])[0] < 0.01);
        assert!(Camera::VLog.develop([1.0; 3])[0] > 0.97);
        // Colours are stronger than in the flat recording.
        let o = Camera::VLog.develop([0.55, 0.42, 0.40]);
        assert!(o[0] - o[2] > 0.15 + 0.05, "{o:?}");
        assert_eq!(Camera::Normal.develop([0.1, 0.2, 0.3]), [0.1, 0.2, 0.3]);
    }
}
