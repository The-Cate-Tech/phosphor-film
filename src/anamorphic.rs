// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Making squeezed footage seamless (0.1.1). The maths lives in
//! `desqueeze.rs`; this is the workflow around it:
//!
//! * **The film follows the footage.** Until you choose a shape yourself,
//!   the project's shape tracks the first video clip *after* desqueeze, so
//!   setting 1.33x on that clip makes the film 2.36:1 straight away.
//! * **Project lens.** One lens for the whole project; every new video clip
//!   arrives already desqueezed.
//! * **"Apply to all clips like this"**: same recorded size, same lens.
//! * **Ask on import.** 4:3 and 3:2 (open gate) clips are usually shot with
//!   anamorphic glass, so Film asks once, offering your lenses.
//! * **Lens in the file.** Captures (and any file Film tags) carry the lens
//!   in a `comment` tag, so they land desqueezed with no clicks.
//! * **Squeezed view** for the viewer's A/B toggle.

use crate::desqueeze::{fit_within, Desqueeze};
use crate::project::{ClipKind, Project};

/// Recorded shapes this narrow are usually anamorphic (4:3 = 1.33, 3:2 = 1.5).
pub const ANAMORPHIC_HINT_MAX_ASPECT: f64 = 1.55;

pub fn suggests_anamorphic(w: u32, h: u32) -> bool {
    h > 0 && (w as f64 / h as f64) <= ANAMORPHIC_HINT_MAX_ASPECT
}

/// The first video clip on the timeline (by start time) with a picture.
fn first_video(p: &Project) -> Option<&crate::project::Clip> {
    p.video
        .clips
        .iter()
        .filter(|c| {
            matches!(
                c.kind,
                ClipKind::Media {
                    has_video: true,
                    ..
                }
            )
        })
        .min_by(|a, b| {
            a.start
                .partial_cmp(&b.start)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// Recompute the film's shape from the first video clip when the project
/// still follows its footage. Returns the new size if it changed.
pub fn follow_canvas(p: &mut Project) -> Option<(u32, u32)> {
    if !p.canvas_auto {
        return None;
    }
    let c = first_video(p)?;
    let ClipKind::Media { src_w, src_h, .. } = c.kind else {
        return None;
    };
    if src_w == 0 || src_h == 0 {
        return None;
    }
    let g = c.desqueeze.geometry(src_w, src_h);
    let (w, h) = fit_within(g.out_w, g.out_h, 8192, 4320);
    if (w, h) != (p.canvas.width, p.canvas.height) {
        p.canvas.width = w;
        p.canvas.height = h;
        return Some((w, h));
    }
    None
}

/// Copy clip `id`'s desqueeze to every video clip recorded at the same size.
/// Returns how many other clips changed.
pub fn apply_to_matching(p: &mut Project, id: u64) -> usize {
    let Some((_, src)) = p.find(id) else { return 0 };
    let (d, size) = match &src.kind {
        ClipKind::Media { src_w, src_h, .. } => (src.desqueeze.clone(), (*src_w, *src_h)),
        _ => return 0,
    };
    let mut n = 0;
    for c in p.video.clips.iter_mut() {
        if c.id == id {
            continue;
        }
        if let ClipKind::Media {
            src_w,
            src_h,
            has_video: true,
            ..
        } = c.kind
        {
            if (src_w, src_h) == size && c.desqueeze != d {
                c.desqueeze = d.clone();
                n += 1;
            }
        }
    }
    n
}

/// Prefix of the comment tag Film writes into files it records.
pub const TAG_PREFIX: &str = "phosphor-film:desqueeze=";

pub fn to_tag(d: &Desqueeze) -> String {
    format!(
        "{TAG_PREFIX}{}",
        serde_json::to_string(d).unwrap_or_default()
    )
}

/// Find Film's desqueeze in a file's comment/description tags.
pub fn from_tag(text: &str) -> Option<Desqueeze> {
    let i = text.find(TAG_PREFIX)?;
    let json = &text[i + TAG_PREFIX.len()..];
    // Tolerate text after the JSON (other tools append to comments).
    let mut de = serde_json::Deserializer::from_str(json).into_iter::<Desqueeze>();
    de.next()?.ok()
}

/// What to do with a new video clip's desqueeze, in priority order.
#[derive(Debug, PartialEq)]
pub enum ImportLens {
    /// The file says which lens it was shot with.
    FromFile(Desqueeze),
    /// The project has a lens set.
    Project(Desqueeze),
    /// Shape suggests anamorphic and there's no lens yet: ask.
    Ask,
    /// Leave spherical.
    None,
}

pub fn decide(
    tag: Option<Desqueeze>,
    project_lens: Option<&Desqueeze>,
    w: u32,
    h: u32,
) -> ImportLens {
    if let Some(d) = tag {
        return ImportLens::FromFile(d);
    }
    if let Some(d) = project_lens {
        return ImportLens::Project(d.clone());
    }
    if suggests_anamorphic(w, h) {
        return ImportLens::Ask;
    }
    ImportLens::None
}

/// Preview-only copy of the project with every desqueeze switched off and
/// the film at the first clip's recorded shape: the "squeezed" A/B view.
pub fn squeezed_view(p: &Project) -> Project {
    let mut q = p.clone();
    for c in q.video.clips.iter_mut() {
        c.desqueeze = Desqueeze::default();
    }
    if let Some(c) = first_video(&q) {
        if let ClipKind::Media { src_w, src_h, .. } = c.kind {
            if src_w > 0 && src_h > 0 {
                let (w, h) = fit_within(src_w, src_h, 8192, 4320);
                q.canvas.width = w;
                q.canvas.height = h;
            }
        }
    }
    q
}

/// If every video clip shares one plain sideways squeeze, the factor: the
/// film can then be exported with its recorded pixels plus an aspect flag.
pub fn uniform_squeeze(p: &Project) -> Option<f64> {
    let mut f: Option<f64> = None;
    for c in &p.video.clips {
        if let ClipKind::Media {
            has_video: true, ..
        } = c.kind
        {
            let d = &c.desqueeze;
            if d.factor <= 1.0 || d.direction != crate::desqueeze::Direction::StretchWidth {
                return None;
            }
            match f {
                None => f = Some(d.factor),
                Some(x) if (x - d.factor).abs() < 1e-6 => {}
                _ => return None,
            }
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Clip, TrackRef};

    fn clip(w: u32, h: u32, start: f64) -> Clip {
        Clip {
            id: 0,
            kind: ClipKind::Media {
                path: "/a.mov".into(),
                has_video: true,
                has_audio: true,
                src_w: w,
                src_h: h,
                src_duration: 10.0,
            },
            start,
            inpoint: 0.0,
            duration: 10.0,
            grade: Default::default(),
            desqueeze: Default::default(),
            volume: 1.0,
            muted: false,
            fx: Default::default(),
        }
    }

    #[test]
    fn film_follows_first_clip_after_desqueeze() {
        let mut p = Project::default();
        let id = crate::edit::add_clip(&mut p, TrackRef::Video, clip(3840, 2160, 0.0), 0.0);
        follow_canvas(&mut p);
        assert_eq!((p.canvas.width, p.canvas.height), (3840, 2160));
        p.find_mut(id).unwrap().1.desqueeze.factor = 1.33;
        assert_eq!(follow_canvas(&mut p), Some((5106, 2160)));
        // Once the user picks a shape, it stays.
        p.canvas_auto = false;
        p.find_mut(id).unwrap().1.desqueeze.factor = 2.0;
        assert_eq!(follow_canvas(&mut p), None);
        assert_eq!(p.canvas.width, 5106);
    }

    #[test]
    fn apply_to_matching_only_same_size() {
        let mut p = Project::default();
        let a = crate::edit::add_clip(&mut p, TrackRef::Video, clip(3328, 2496, 0.0), 0.0);
        crate::edit::add_clip(&mut p, TrackRef::Video, clip(3328, 2496, 10.0), 10.0);
        crate::edit::add_clip(&mut p, TrackRef::Video, clip(3840, 2160, 20.0), 20.0);
        p.find_mut(a).unwrap().1.desqueeze.factor = 2.0;
        assert_eq!(apply_to_matching(&mut p, a), 1);
        let f: Vec<f64> = p.video.clips.iter().map(|c| c.desqueeze.factor).collect();
        assert_eq!(f, vec![2.0, 2.0, 1.0]);
    }

    #[test]
    fn tag_round_trip_and_tolerance() {
        let d = Desqueeze {
            factor: 1.75,
            lens_name: Some("Kowa adapter".into()),
            ..Default::default()
        };
        let t = format!("recorded by a capture card; {} ; extra", to_tag(&d));
        assert_eq!(from_tag(&t), Some(d));
        assert_eq!(from_tag("nothing here"), None);
    }

    #[test]
    fn import_decision_order() {
        let tag = Desqueeze {
            factor: 1.5,
            ..Default::default()
        };
        let lens = Desqueeze {
            factor: 1.33,
            ..Default::default()
        };
        assert_eq!(
            decide(Some(tag.clone()), Some(&lens), 3840, 2160),
            ImportLens::FromFile(tag)
        );
        assert_eq!(
            decide(None, Some(&lens), 3840, 2160),
            ImportLens::Project(lens)
        );
        assert_eq!(decide(None, None, 3328, 2496), ImportLens::Ask);
        assert_eq!(decide(None, None, 5952, 3968), ImportLens::Ask);
        assert_eq!(decide(None, None, 3840, 2160), ImportLens::None);
    }

    #[test]
    fn squeezed_view_turns_everything_off() {
        let mut p = Project::default();
        let id = crate::edit::add_clip(&mut p, TrackRef::Video, clip(3840, 2160, 0.0), 0.0);
        p.find_mut(id).unwrap().1.desqueeze.factor = 1.33;
        follow_canvas(&mut p);
        let q = squeezed_view(&p);
        assert_eq!(q.canvas.width, 3840);
        assert_eq!(q.video.clips[0].desqueeze.factor, 1.0);
    }

    #[test]
    fn uniform_squeeze_detects_mixed() {
        let mut p = Project::default();
        let a = crate::edit::add_clip(&mut p, TrackRef::Video, clip(3840, 2160, 0.0), 0.0);
        let b = crate::edit::add_clip(&mut p, TrackRef::Video, clip(3840, 2160, 10.0), 10.0);
        assert_eq!(uniform_squeeze(&p), None);
        p.find_mut(a).unwrap().1.desqueeze.factor = 1.33;
        p.find_mut(b).unwrap().1.desqueeze.factor = 1.33;
        assert_eq!(uniform_squeeze(&p), Some(1.33));
        p.find_mut(b).unwrap().1.desqueeze.factor = 1.5;
        assert_eq!(uniform_squeeze(&p), None);
    }
}
