// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Anamorphic desqueeze.
//!
//! An anamorphic lens squeezes the picture sideways by a fixed factor; the
//! camera records it squeezed and the editor has to stretch it back. The
//! factor belongs to the lens. Whether you shot full frame or Super 35
//! (Lumix "APS-C") changes two things, and that is what the S35/FF choice is
//! for (docs/DESQUEEZE.md):
//!
//! * which built-in presets are offered (lenses are made to cover one or the
//!   other), and
//! * whether a lens that only covers Super 35, used in full-frame mode, needs
//!   its dark corners cropped away: Film can take the centre Super 35 area of
//!   full-frame footage (1/1.5 of the width and height) before stretching.
//!
//! Odd lenses get "My lenses": any factor from 1.01 to 3.00, a name, a
//! coverage, an extra vignette crop and a note, saved for reuse.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Coverage {
    FullFrame,
    Super35,
}

impl Coverage {
    pub fn label(self) -> &'static str {
        match self {
            Coverage::FullFrame => "Full frame",
            Coverage::Super35 => "Super 35 / APS-C",
        }
    }
}

/// Lumix S5II/S5IIX APS-C (Super 35) crop factor.
pub const S35_CROP: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    /// Make the picture wider; keeps every recorded line. The usual choice.
    StretchWidth,
    /// Make the picture shorter; keeps the recorded width (smaller files).
    SquashHeight,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desqueeze {
    /// 1.0 = spherical lens, no desqueeze.
    pub factor: f64,
    pub direction: Direction,
    /// What the lens covers.
    pub lens_coverage: Coverage,
    /// The camera's image area when this clip was shot.
    pub footage_area: Coverage,
    /// Extra crop on every side for lenses that vignette a little, 0..=0.4
    /// of the width/height in total.
    pub vignette_crop: f64,
    /// Crop the result to a delivery shape (width / height), e.g. 2.39.
    pub crop_to_aspect: Option<f64>,
    /// Name of the "My lenses" entry this came from, if any.
    pub lens_name: Option<String>,
}

impl Default for Desqueeze {
    fn default() -> Self {
        Desqueeze {
            factor: 1.0,
            direction: Direction::StretchWidth,
            lens_coverage: Coverage::FullFrame,
            footage_area: Coverage::FullFrame,
            vignette_crop: 0.0,
            crop_to_aspect: None,
            lens_name: None,
        }
    }
}

pub const MIN_FACTOR: f64 = 1.01;
pub const MAX_FACTOR: f64 = 3.0;

/// Plain factors for the lens menus, for lenses without a name here.
pub const FACTORS: &[f64] = &[1.25, 1.33, 1.35, 1.5, 1.55, 1.6, 1.65, 1.8, 2.0];

/// "1.60x", or "1.575x" where the third digit matters.
pub fn times(f: f64) -> String {
    let t = format!("{f:.3}");
    format!("{}x", t.strip_suffix('0').unwrap_or(&t))
}

/// One line of a lens menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Off,
    Lens(Lens),
    Factor(f64),
}

/// The lens menu: off, your own lenses, the ones Film knows, plain factors.
pub fn choices(mine: &[Lens]) -> Vec<Choice> {
    let mut v = vec![Choice::Off];
    v.extend(mine.iter().cloned().map(Choice::Lens));
    v.extend(known_lenses().into_iter().map(Choice::Lens));
    v.extend(FACTORS.iter().map(|f| Choice::Factor(*f)));
    v
}

impl Choice {
    pub fn label(&self) -> String {
        match self {
            Choice::Off => "Normal lens (no squeeze)".into(),
            Choice::Lens(l) if l.name.contains(&times(l.factor)) => l.name.clone(),
            Choice::Lens(l) => format!("{} · {}", l.name, times(l.factor)),
            Choice::Factor(f) => format!("Any {} lens", times(*f)),
        }
    }

    /// Set a clip up for this lens. How it was shot and what it's cropped
    /// to are about the clip and the film, so they stay.
    pub fn apply(&self, d: &mut Desqueeze) {
        match self {
            Choice::Off => {
                d.factor = 1.0;
                d.lens_name = None;
                d.lens_coverage = d.footage_area;
                d.vignette_crop = 0.0;
            }
            Choice::Lens(l) => {
                d.factor = l.factor;
                d.lens_name = Some(l.name.clone());
                d.lens_coverage = l.coverage;
                d.vignette_crop = l.vignette_crop;
            }
            Choice::Factor(f) => {
                d.factor = *f;
                d.lens_name = None;
            }
        }
    }

    fn is(&self, d: &Desqueeze) -> bool {
        let same = |f: f64| (f - d.factor).abs() < 0.0005;
        match self {
            Choice::Off => d.factor <= 1.0,
            Choice::Lens(l) => d.lens_name.as_ref() == Some(&l.name) && same(l.factor),
            Choice::Factor(f) => d.lens_name.is_none() && same(*f),
        }
    }
}

/// Which line a clip is on. None: a factor of its own.
pub fn chosen(menu: &[Choice], d: &Desqueeze) -> Option<usize> {
    menu.iter().position(|c| c.is(d))
}

/// Delivery shapes offered for "crop to".
pub const DELIVERY_ASPECTS: &[(&str, f64)] = &[
    ("2.76:1 (Ultra Panavision)", 2.76),
    ("2.40:1", 2.40),
    ("2.39:1 (scope)", 2.39),
    ("2.35:1", 2.35),
    ("2:1", 2.0),
    ("1.85:1 (flat)", 1.85),
    ("16:9", 16.0 / 9.0),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lens {
    pub name: String,
    pub factor: f64,
    pub coverage: Coverage,
    #[serde(default)]
    pub vignette_crop: f64,
    #[serde(default)]
    pub notes: String,
}

/// Lenses Film knows by name (Sirui's anamorphics, as listed by Sirui in
/// 2026). Mind the 135mm Venus: 1.8x, unlike its siblings.
pub fn known_lenses() -> Vec<Lens> {
    use Coverage::{FullFrame, Super35};
    [
        ("Sirui 24/35/50/75mm 1.33x (S35)", 1.33, Super35),
        ("Sirui AF 20/40mm 1.33x (S35)", 1.33, Super35),
        ("Sirui Venus 35/50/75/100/150mm", 1.6, FullFrame),
        ("Sirui Venus 135mm", 1.8, FullFrame),
        ("Sirui Venus 1.6x + 1.25x adapter", 2.0, FullFrame),
        ("Sirui Venus 135mm + 1.25x adapter", 2.25, FullFrame),
        ("Sirui Saturn 35/50/75mm", 1.6, FullFrame),
        ("Sirui IronStar (all)", 1.5, FullFrame),
        ("Sirui Astra 50/75/100mm", 1.33, FullFrame),
    ]
    .into_iter()
    .map(|(name, factor, coverage)| Lens {
        name: name.into(),
        factor,
        coverage,
        vignette_crop: 0.0,
        notes: String::new(),
    })
    .collect()
}

impl Lens {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("give the lens a name".into());
        }
        if !(MIN_FACTOR..=MAX_FACTOR).contains(&self.factor) {
            return Err(format!(
                "squeeze factor must be between {MIN_FACTOR:.2}x and {MAX_FACTOR:.2}x"
            ));
        }
        if !(0.0..=0.4).contains(&self.vignette_crop) {
            return Err("vignette crop must be 0 to 40%".into());
        }
        Ok(())
    }

    pub fn to_desqueeze(&self, footage_area: Coverage) -> Desqueeze {
        Desqueeze {
            factor: self.factor,
            lens_coverage: self.coverage,
            footage_area,
            vignette_crop: self.vignette_crop,
            lens_name: Some(self.name.clone()),
            ..Default::default()
        }
    }
}

/// The source rectangle that is kept, in source pixels (x, y, w, h).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Result of working out one clip's geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// Part of the recorded frame that is kept.
    pub keep: Rect,
    /// Shape of the picture after desqueeze and crops (even numbers).
    pub out_w: u32,
    pub out_h: u32,
}

impl Geometry {
    pub fn aspect(&self) -> f64 {
        self.out_w as f64 / self.out_h as f64
    }
}

fn even(v: f64) -> u32 {
    let r = v.round().max(2.0) as u32;
    r - (r % 2)
}

impl Desqueeze {
    pub fn is_active(&self) -> bool {
        self.factor > 1.0
            || self.vignette_crop > 0.0
            || self.crop_to_aspect.is_some()
            || self.s35_lens_on_ff()
    }

    /// A Super 35 lens on full-frame footage: corners will be dark.
    pub fn s35_lens_on_ff(&self) -> bool {
        self.lens_coverage == Coverage::Super35 && self.footage_area == Coverage::FullFrame
    }

    /// Plain-language warnings to show beside the settings.
    pub fn warnings(&self) -> Vec<String> {
        let mut w = Vec::new();
        if self.s35_lens_on_ff() {
            w.push(
                "This lens covers Super 35 but the clip was shot full frame, so Film \
                 scales up the centre Super 35 area, without the dark corners. If your \
                 lens covers more, set \u{201c}Lens covers\u{201d} to Full frame and trim by hand."
                    .to_string(),
            );
        }
        if self.factor > 1.0 && !(MIN_FACTOR..=MAX_FACTOR).contains(&self.factor) {
            w.push(format!(
                "{} is outside the {MIN_FACTOR:.2}x to {MAX_FACTOR:.2}x range Film supports.",
                times(self.factor)
            ));
        }
        w
    }

    /// Work out what part of a `src_w` x `src_h` frame is kept and the shape
    /// of the result.
    pub fn geometry(&self, src_w: u32, src_h: u32) -> Geometry {
        let (sw, sh) = (src_w as f64, src_h as f64);
        let factor = self.factor.clamp(1.0, MAX_FACTOR);
        // 1. Super 35 area of full-frame footage.
        let mut keep = Rect {
            x: 0.0,
            y: 0.0,
            w: sw,
            h: sh,
        };
        if self.s35_lens_on_ff() {
            keep.w = sw / S35_CROP;
            keep.h = sh / S35_CROP;
        }
        // 2. Extra vignette crop (same share off width and height).
        let v = self.vignette_crop.clamp(0.0, 0.4);
        keep.w *= 1.0 - v;
        keep.h *= 1.0 - v;
        // 3. Desqueeze.
        let (mut ow, mut oh) = match self.direction {
            Direction::StretchWidth => (keep.w * factor, keep.h),
            Direction::SquashHeight => (keep.w, keep.h / factor),
        };
        // 4. Delivery crop, done by trimming the kept rect further.
        if let Some(a) = self.crop_to_aspect {
            let cur = ow / oh;
            if cur > a {
                let new_ow = oh * a;
                keep.w *= new_ow / ow;
                ow = new_ow;
            } else if cur < a {
                let new_oh = ow / a;
                keep.h *= new_oh / oh;
                oh = new_oh;
            }
        }
        keep.x = (sw - keep.w) / 2.0;
        keep.y = (sh - keep.h) / 2.0;
        Geometry {
            keep,
            out_w: even(ow),
            out_h: even(oh),
        }
    }
}

/// Fit a canvas size under encoder limits, keeping the shape.
/// H.264 encoders (NVENC included) top out at 4096 wide; HEVC at 8192.
pub fn fit_within(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let s = (max_w as f64 / w as f64)
        .min(max_h as f64 / h as f64)
        .min(1.0);
    (even(w as f64 * s), even(h as f64 * s))
}

/// Where a source frame lands on the canvas, in canvas pixels. Negative
/// positions push the cropped-away parts off the edges. This maps straight
/// onto GES video source child properties posx/posy/width/height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub posx: i32,
    pub posy: i32,
    pub width: i32,
    pub height: i32,
}

/// Place `src` (with its desqueeze) on a canvas, filling it ("cover") or
/// fitting inside it with bars ("contain").
pub fn place(
    d: &Desqueeze,
    src_w: u32,
    src_h: u32,
    canvas_w: u32,
    canvas_h: u32,
    cover: bool,
) -> Placement {
    let g = d.geometry(src_w, src_h);
    let (cw, ch) = (canvas_w as f64, canvas_h as f64);
    let sx = cw / g.out_w as f64;
    let sy = ch / g.out_h as f64;
    let s = if cover { sx.max(sy) } else { sx.min(sy) };
    // Size of the visible (kept) picture on the canvas.
    let vis_w = g.out_w as f64 * s;
    let vis_h = g.out_h as f64 * s;
    // Scale from kept source pixels to canvas pixels, per axis.
    let px = vis_w / g.keep.w;
    let py = vis_h / g.keep.h;
    let full_w = src_w as f64 * px;
    let full_h = src_h as f64 * py;
    let off_x = (cw - vis_w) / 2.0 - g.keep.x * px;
    let off_y = (ch - vis_h) / 2.0 - g.keep.y * py;
    Placement {
        posx: off_x.round() as i32,
        posy: off_y.round() as i32,
        width: full_w.round() as i32,
        height: full_h.round() as i32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_lenses_are_sound() {
        let l = known_lenses();
        for x in &l {
            x.validate().unwrap();
            assert_eq!(l.iter().filter(|y| y.name == x.name).count(), 1);
        }
        let v = |n: &str| l.iter().find(|x| x.name == n).unwrap().factor;
        assert_eq!(v("Sirui Venus 135mm"), 1.8);
        // An S35 lens on a full-frame 6K clip is cropped to what it covers.
        let d = l[0].to_desqueeze(Coverage::FullFrame);
        let g = d.geometry(5952, 3968);
        assert!((g.aspect() - 1.5 * 1.33).abs() < 0.01, "{}", g.aspect());
    }

    #[test]
    fn the_menu_shows_what_a_clip_has() {
        let mine = [Lens {
            name: "My odd one".into(),
            factor: 1.575,
            coverage: Coverage::Super35,
            vignette_crop: 0.05,
            notes: String::new(),
        }];
        let menu = choices(&mine);
        assert_eq!(menu[1].label(), "My odd one · 1.575x");
        // Every line, once picked, is the line shown.
        for (i, c) in menu.iter().enumerate() {
            let mut d = Desqueeze {
                crop_to_aspect: Some(2.39),
                ..Default::default()
            };
            c.apply(&mut d);
            assert_eq!(chosen(&menu, &d), Some(i), "{}", c.label());
            assert_eq!(d.crop_to_aspect, Some(2.39));
        }
        // A factor of its own isn't "no squeeze".
        let mut d = Desqueeze {
            factor: 1.47,
            ..Default::default()
        };
        assert_eq!(chosen(&menu, &d), None);
        // Off leaves nothing behind.
        menu[1].apply(&mut d);
        menu[0].apply(&mut d);
        assert_eq!(d, Desqueeze::default());
        assert_eq!(
            (times(1.6), times(1.33), times(1.575)),
            ("1.60x".into(), "1.33x".into(), "1.575x".into())
        );
    }

    #[test]
    fn spherical_is_untouched() {
        let g = Desqueeze::default().geometry(3840, 2160);
        assert_eq!((g.out_w, g.out_h), (3840, 2160));
        assert!(!Desqueeze::default().is_active());
    }

    #[test]
    fn s5ii_4k_with_133x_gives_scope() {
        let d = Desqueeze {
            factor: 1.33,
            ..Default::default()
        };
        let g = d.geometry(3840, 2160);
        assert_eq!(g.out_h, 2160);
        assert_eq!(g.out_w, 5106);
        assert!((g.aspect() - 2.364).abs() < 0.01);
    }

    #[test]
    fn open_gate_2x_and_crop_239() {
        // S5II 6K 3:2 open gate with a 2x lens, delivered at 2.39:1.
        let d = Desqueeze {
            factor: 2.0,
            crop_to_aspect: Some(2.39),
            ..Default::default()
        };
        let g = d.geometry(5952, 3968);
        // 3:2 * 2 = 3.0:1, so width is cropped to reach 2.39.
        assert!((g.aspect() - 2.39).abs() < 0.01);
        assert_eq!(g.out_h, 3968);
        assert!(g.keep.w < 5952.0 && g.keep.x > 0.0);
    }

    #[test]
    fn squash_height_keeps_width() {
        let d = Desqueeze {
            factor: 1.5,
            direction: Direction::SquashHeight,
            ..Default::default()
        };
        let g = d.geometry(3840, 2160);
        assert_eq!((g.out_w, g.out_h), (3840, 1440));
    }

    #[test]
    fn s35_lens_on_ff_crops_centre() {
        let d = Desqueeze {
            factor: 1.33,
            lens_coverage: Coverage::Super35,
            footage_area: Coverage::FullFrame,
            ..Default::default()
        };
        let g = d.geometry(5952, 3968);
        assert!((g.keep.w - 3968.0).abs() < 1.0 && (g.keep.h - 2645.33).abs() < 1.0);
        assert!((g.keep.x - 992.0).abs() < 1.0);
        assert_eq!(d.warnings().len(), 1);
    }

    #[test]
    fn s35_lens_on_s35_footage_no_crop() {
        let d = Desqueeze {
            factor: 1.33,
            lens_coverage: Coverage::Super35,
            footage_area: Coverage::Super35,
            ..Default::default()
        };
        let g = d.geometry(3840, 2160);
        assert_eq!(g.keep.w, 3840.0);
        assert!(d.warnings().is_empty());
    }

    #[test]
    fn odd_factor_and_vignette() {
        let d = Lens {
            name: "Old projection adapter".into(),
            factor: 1.75,
            coverage: Coverage::FullFrame,
            vignette_crop: 0.1,
            notes: String::new(),
        }
        .to_desqueeze(Coverage::FullFrame);
        let g = d.geometry(3840, 2160);
        assert_eq!(g.out_h, 1944);
        assert_eq!(g.out_w, 6048);
    }

    #[test]
    fn lens_validation() {
        let mut l = Lens {
            name: "x".into(),
            factor: 3.5,
            coverage: Coverage::Super35,
            vignette_crop: 0.0,
            notes: String::new(),
        };
        assert!(l.validate().is_err());
        l.factor = 1.3;
        assert!(l.validate().is_ok());
    }

    #[test]
    fn placement_fills_canvas_exactly() {
        let d = Desqueeze {
            factor: 2.0,
            crop_to_aspect: Some(2.39),
            ..Default::default()
        };
        let g = d.geometry(5952, 3968);
        let (cw, ch) = fit_within(g.out_w, g.out_h, 4096, 2160);
        let p = place(&d, 5952, 3968, cw, ch, true);
        // Kept area maps onto the canvas, full frame overflows both sides.
        assert!(p.posx < 0 && p.posy.abs() <= 1);
        assert!((p.height - ch as i32).abs() <= 1);
        let kept_left = -p.posx as f64;
        let kept_right = p.width as f64 - kept_left - cw as f64;
        assert!((kept_left - kept_right).abs() <= 2.0);
    }

    #[test]
    fn fit_within_limits() {
        assert_eq!(fit_within(11904, 3968, 8192, 4320), (8192, 2730));
        assert_eq!(fit_within(1920, 1080, 4096, 2160), (1920, 1080));
    }
}
