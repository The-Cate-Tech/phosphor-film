// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Title cards and credits.
//!
//! A title is a clip on the video track, so beginners move and cut it like
//! any other clip. It is drawn by GES's title source (Pango text), which
//! means every font installed on the system is available, with the font
//! picker showing them all.
//!
//! Animations are keyframes on the title's position and on an alpha effect.
//! They are named presets so Phosphor (or a GGUF model) can ask for them by
//! name through the command bus: `{"cmd":"title.animate","id":7,"animation":"rise"}`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TitleKind {
    /// Text that sits on screen.
    Card,
    /// Text that scrolls up from the bottom to off the top.
    Credits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Animation {
    None,
    /// Fade in over the first second, out over the last.
    Fade,
    /// Rise into place from a little lower while fading in.
    Rise,
    /// Slow upward drift for the whole clip (gentle, "Ken Burns" for text).
    Drift,
    /// Fade in, hold, then drop out downward.
    Drop,
}

impl Animation {
    pub const ALL: [Animation; 5] = [
        Animation::None,
        Animation::Fade,
        Animation::Rise,
        Animation::Drift,
        Animation::Drop,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Animation::None => "none",
            Animation::Fade => "fade",
            Animation::Rise => "rise",
            Animation::Drift => "drift",
            Animation::Drop => "drop",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Animation::None => "None",
            Animation::Fade => "Fade in and out",
            Animation::Rise => "Rise into place",
            Animation::Drift => "Slow drift up",
            Animation::Drop => "Drop away at the end",
        }
    }

    pub fn from_id(s: &str) -> Option<Animation> {
        Animation::ALL.into_iter().find(|a| a.id() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VAlign {
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TitleSpec {
    pub kind: TitleKind,
    pub text: String,
    /// Pango font family, e.g. "Inter", "Cinzel", "DejaVu Serif".
    pub font_family: String,
    /// Text height as a share of the picture height (0.02..=0.3).
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    /// 0xAARRGGBB
    pub color: u32,
    /// 0xAARRGGBB; alpha 0 = see-through (text over video above it).
    pub background: u32,
    pub halign: HAlign,
    pub valign: VAlign,
    pub animation: Animation,
    /// A dark box behind the words (name labels).
    pub boxed: bool,
}

/// Ready-made texts for the Text panel: (name, what it's for, spec, over the
/// picture?, seconds).
pub fn templates() -> Vec<(&'static str, &'static str, TitleSpec, bool, f64)> {
    let clear = 0x0000_0000;
    vec![
        (
            "Opening title",
            "Big words on black before the film",
            TitleSpec {
                text: "My film".into(),
                size: 0.12,
                ..Default::default()
            },
            false,
            4.0,
        ),
        (
            "Title over the picture",
            "Big words on top of your footage",
            TitleSpec {
                text: "My film".into(),
                size: 0.12,
                background: clear,
                ..Default::default()
            },
            true,
            4.0,
        ),
        (
            "Name label",
            "Who's talking, bottom left",
            TitleSpec {
                text: "Name\nWhat they do".into(),
                size: 0.045,
                halign: HAlign::Left,
                valign: VAlign::Bottom,
                background: clear,
                animation: Animation::Rise,
                boxed: true,
                ..Default::default()
            },
            true,
            5.0,
        ),
        (
            "Words on screen",
            "A line in the middle of the picture",
            TitleSpec {
                text: "Say something".into(),
                size: 0.07,
                background: clear,
                ..Default::default()
            },
            true,
            3.0,
        ),
        (
            "Credits on black",
            "Names rolling up the screen",
            TitleSpec::credits("Directed by\nYour Name\n\nMade with\nPhosphor Film"),
            false,
            12.0,
        ),
        (
            "Credits over the picture",
            "Names rolling over the last scene",
            TitleSpec {
                background: clear,
                ..TitleSpec::credits("Directed by\nYour Name\n\nMade with\nPhosphor Film")
            },
            true,
            12.0,
        ),
    ]
}

impl Default for TitleSpec {
    fn default() -> Self {
        TitleSpec {
            kind: TitleKind::Card,
            text: "Your title".into(),
            font_family: "Inter".into(),
            size: 0.08,
            bold: true,
            italic: false,
            color: 0xFFE3_E6EC,
            background: 0xFF00_0000,
            halign: HAlign::Center,
            valign: VAlign::Center,
            animation: Animation::Fade,
            boxed: false,
        }
    }
}

impl TitleSpec {
    pub fn credits(text: &str) -> TitleSpec {
        TitleSpec {
            kind: TitleKind::Credits,
            text: text.into(),
            size: 0.045,
            bold: false,
            animation: Animation::None,
            ..Default::default()
        }
    }

    /// Pango font description for a picture `height` pixels tall.
    pub fn font_desc(&self, height: u32) -> String {
        let px = (self.size.clamp(0.02, 0.3) * height as f64)
            .round()
            .max(8.0);
        // Pango sizes in points; GES renders at 72 dpi-equivalent, so px == pt.
        let mut d = self.font_family.trim().to_string();
        if d.is_empty() {
            d = "Sans".into();
        }
        if self.bold {
            d.push_str(" Bold");
        }
        if self.italic {
            d.push_str(" Italic");
        }
        format!("{d} {px}")
    }

    pub fn lines(&self) -> usize {
        self.text.lines().count().max(1)
    }

    /// How far credits roll, in picture heights.
    fn travel(&self, tall: f64) -> f64 {
        1.2 + self.lines() as f64 * self.size * 1.4 / tall.max(0.1)
    }

    /// Credits speed as heights per second, and back to a length.
    pub fn credits_speed(&self, duration: f64) -> f64 {
        self.travel(1.0) / duration.max(0.1)
    }
    pub fn credits_length(&self, speed: f64) -> f64 {
        self.travel(1.0) / speed.max(0.01)
    }

    /// Keyframes for the title's vertical position (GES `ypos`, 0 = top,
    /// 1 = bottom, used with valignment=position) and opacity, as
    /// (seconds from clip start, value) lists.
    /// `tall` = how much taller than the text's yardstick the picture is
    /// (1 for wide films, 1.78 for 9:16).
    pub fn keyframes(&self, duration: f64, tall: f64) -> Keyframes {
        let base_y = match self.valign {
            VAlign::Top => 0.1,
            VAlign::Center => 0.5,
            VAlign::Bottom => 0.85,
        };
        let d = duration.max(0.1);
        let fade = (d / 4.0).min(1.0);
        if self.kind == TitleKind::Credits {
            // Start just below the picture, end with the last line above it.
            let travel = self.travel(tall);
            return Keyframes {
                ypos: vec![(0.0, 1.1), (d, 1.1 - travel)],
                alpha: vec![],
            };
        }
        match self.animation {
            Animation::None => Keyframes {
                ypos: vec![(0.0, base_y)],
                alpha: vec![],
            },
            Animation::Fade => Keyframes {
                ypos: vec![(0.0, base_y)],
                alpha: vec![(0.0, 0.0), (fade, 1.0), (d - fade, 1.0), (d, 0.0)],
            },
            Animation::Rise => Keyframes {
                ypos: vec![(0.0, base_y + 0.08), (fade * 1.5, base_y)],
                alpha: vec![(0.0, 0.0), (fade * 1.5, 1.0)],
            },
            Animation::Drift => Keyframes {
                ypos: vec![(0.0, base_y + 0.03), (d, base_y - 0.03)],
                alpha: vec![(0.0, 0.0), (fade, 1.0), (d - fade, 1.0), (d, 0.0)],
            },
            Animation::Drop => Keyframes {
                ypos: vec![(0.0, base_y), (d - fade, base_y), (d, base_y + 0.15)],
                alpha: vec![(0.0, 0.0), (fade, 1.0), (d - fade, 1.0), (d, 0.0)],
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keyframes {
    pub ypos: Vec<(f64, f64)>,
    pub alpha: Vec<(f64, f64)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_desc_scales_with_height() {
        let t = TitleSpec {
            font_family: "Cinzel".into(),
            size: 0.1,
            bold: true,
            ..Default::default()
        };
        assert_eq!(t.font_desc(1080), "Cinzel Bold 108");
        assert_eq!(t.font_desc(2160), "Cinzel Bold 216");
    }

    #[test]
    fn credits_roll_off_the_top() {
        let t = TitleSpec::credits("A\nB\nC\nD\nE\nF\nG\nH");
        let k = t.keyframes(20.0, 1.0);
        assert_eq!(k.ypos.first().unwrap().1, 1.1);
        assert!(k.ypos.last().unwrap().1 < -0.4);
    }

    #[test]
    fn fade_is_symmetric() {
        let k = TitleSpec::default().keyframes(6.0, 1.0);
        assert_eq!(k.alpha.first().unwrap().1, 0.0);
        assert_eq!(k.alpha.last().unwrap().1, 0.0);
        assert_eq!(k.alpha[1], (1.0, 1.0));
    }

    #[test]
    fn animation_ids_round_trip() {
        for a in Animation::ALL {
            assert_eq!(Animation::from_id(a.id()), Some(a));
        }
    }
}
