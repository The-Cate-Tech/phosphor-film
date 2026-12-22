// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Captions: timed words over the whole film. Typed by hand, imported from
//! an .srt file, or written by a local speech model (see `model.rs`).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Caption {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptionStyle {
    /// Draw them into the picture. Off = only save the .srt file.
    pub burn_in: bool,
    pub font_family: String,
    /// Share of the picture height.
    pub size: f64,
    /// 0xAARRGGBB
    pub color: u32,
    /// Height on screen: 0 = top, 1 = bottom.
    pub position: f64,
    /// Dark box behind the words.
    pub boxed: bool,
}

impl Default for CaptionStyle {
    fn default() -> Self {
        CaptionStyle {
            burn_in: true,
            font_family: "Inter".into(),
            size: 0.05,
            color: 0xFFFF_FFFF,
            position: 0.9,
            boxed: true,
        }
    }
}

fn stamp(t: f64) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

fn parse_stamp(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let mut t = 0.0;
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    for p in parts {
        t = t * 60.0 + p.trim().parse::<f64>().ok()?;
    }
    Some(t)
}

pub fn to_srt(c: &[Caption]) -> String {
    let mut c: Vec<&Caption> = c.iter().filter(|c| !c.text.trim().is_empty()).collect();
    c.sort_by(|a, b| a.start.total_cmp(&b.start));
    c.iter()
        .enumerate()
        .map(|(i, c)| {
            format!(
                "{}\n{} --> {}\n{}\n\n",
                i + 1,
                stamp(c.start),
                stamp(c.end),
                c.text.trim()
            )
        })
        .collect()
}

/// Reads .srt (and simple .vtt). Tolerates a BOM, Windows line ends,
/// missing numbers and `<i>` tags, which real files are full of.
pub fn from_srt(text: &str) -> Result<Vec<Caption>, String> {
    let text = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut out: Vec<Caption> = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(l) = lines.next() {
        let Some((a, b)) = l.split_once("-->") else {
            continue;
        };
        let (Some(start), Some(end)) = (
            parse_stamp(a),
            parse_stamp(b.split_whitespace().next().unwrap_or("")),
        ) else {
            continue;
        };
        let mut words = Vec::new();
        while let Some(n) = lines.peek() {
            if n.trim().is_empty() {
                break;
            }
            words.push(strip_tags(n.trim()));
            lines.next();
        }
        let t = words.join("\n").trim().to_string();
        if !t.is_empty() && end > start {
            out.push(Caption {
                start,
                end,
                text: t,
            });
        }
    }
    if out.is_empty() {
        return Err("no captions found in that file".into());
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(out)
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        // Only real markup (<i>, </b>, <font ...>), so "3 < 4" survives.
        let tail = &rest[i + 1..];
        let is_tag = tail.starts_with(|c: char| c == '/' || c.is_ascii_alphabetic());
        match (is_tag, tail.find('>')) {
            (true, Some(j)) => {
                out.push_str(&rest[..i]);
                rest = &tail[j + 1..];
            }
            _ => {
                out.push_str(&rest[..=i]);
                rest = tail;
            }
        }
    }
    out + rest
}

/// Wrap long captions to two readable lines.
pub fn wrap(text: &str, max: usize) -> String {
    let mut out = String::new();
    for (n, para) in text.lines().enumerate() {
        if n > 0 {
            out.push('\n');
        }
        let mut col = 0;
        for w in para.split_whitespace() {
            let len = w.chars().count();
            if col > 0 && col + 1 + len > max {
                out.push('\n');
                col = 0;
            } else if col > 0 {
                out.push(' ');
                col += 1;
            }
            out.push_str(w);
            col += len;
        }
    }
    out
}

/// Time removed from the film: captions inside go, later ones move up.
pub fn delete_range(c: &mut Vec<Caption>, a: f64, b: f64) {
    let len = b - a;
    let at = |t: f64| {
        if t <= a {
            t
        } else if t >= b {
            t - len
        } else {
            a
        }
    };
    for x in c.iter_mut() {
        x.start = at(x.start);
        x.end = at(x.end);
    }
    c.retain(|x| x.end - x.start > 0.05);
}

/// Time inserted (or, when negative, taken away) at `at`.
pub fn shift(c: &mut [Caption], at: f64, by: f64) {
    for x in c.iter_mut().filter(|x| x.start >= at - 1e-6) {
        x.start = (x.start + by).max(0.0);
        x.end = (x.end + by).max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_round_trip() {
        let c = vec![
            Caption {
                start: 1.5,
                end: 3.25,
                text: "Hello there".into(),
            },
            Caption {
                start: 3661.0,
                end: 3662.0,
                text: "Two\nlines".into(),
            },
        ];
        let s = to_srt(&c);
        assert!(s.contains("01:01:01,000 --> 01:01:02,000"));
        assert_eq!(from_srt(&s).unwrap(), c);
    }

    #[test]
    fn messy_srt() {
        let s = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,500 X1:0\r\n<i>Hi</i> 3 < 4\r\n\r\n00:03.000 --> 00:04.000\nno number\n";
        let c = from_srt(s).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].text, "Hi 3 < 4");
        assert_eq!(c[1].start, 3.0);
        assert!(from_srt("not a caption file").is_err());
    }

    #[test]
    fn captions_follow_cuts() {
        let mk = |a, b| Caption {
            start: a,
            end: b,
            text: "x".into(),
        };
        let mut c = vec![mk(0.0, 1.0), mk(2.0, 5.0), mk(3.2, 3.8), mk(6.0, 7.0)];
        delete_range(&mut c, 3.0, 4.0);
        assert_eq!(c.len(), 3);
        assert_eq!((c[1].start, c[1].end), (2.0, 4.0));
        assert_eq!(c[2].start, 5.0);
        shift(&mut c, 2.0, 1.0);
        assert_eq!((c[0].start, c[1].start), (0.0, 3.0));
    }

    #[test]
    fn wrapping() {
        assert_eq!(wrap("one two three four", 9), "one two\nthree\nfour");
    }
}
