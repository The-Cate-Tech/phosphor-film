// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Edits on the project. Each one is a plain function so the timeline UI,
//! the command bus and the tests all go through the same code.
//!
//! Beginner rule: anything that removes or inserts time does it on every
//! track at once ("ripple"), so the sound never drifts out of sync with the
//! picture. Working on one track only leaves a gap instead (shown dimmed).

use crate::project::{Clip, Project, TrackRef, MIN_LEN};
use serde::{Deserialize, Serialize};

const EPS: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "scope", content = "track")]
pub enum Scope {
    /// Every track (keeps sync; ripples).
    All,
    /// One track (leaves a gap).
    One(TrackRef),
}

impl Scope {
    fn tracks(self) -> Vec<TrackRef> {
        match self {
            Scope::All => Project::all_tracks(),
            Scope::One(t) => vec![t],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clipboard {
    pub length: f64,
    /// Clips with `start` relative to the start of the copied range.
    pub items: Vec<(TrackRef, Clip)>,
}

impl Clipboard {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// The part of `c` that lies inside [a, b), or None.
fn piece(c: &Clip, a: f64, b: f64) -> Option<Clip> {
    let s = c.start.max(a);
    let e = c.end().min(b);
    if e - s < MIN_LEN {
        return None;
    }
    let mut p = c.clone();
    p.inpoint = c.inpoint + (s - c.start);
    p.start = s;
    p.duration = e - s;
    Some(p)
}

/// Copy [a, b) from the tracks in `scope`.
pub fn copy_range(p: &Project, a: f64, b: f64, scope: Scope) -> Clipboard {
    let (a, b) = (a.min(b), a.max(b));
    let mut cb = Clipboard {
        length: b - a,
        items: Vec::new(),
    };
    for t in scope.tracks() {
        for c in &p.track(t).clips {
            if let Some(mut pc) = piece(c, a, b) {
                pc.start -= a;
                cb.items.push((t, pc));
            }
        }
    }
    cb
}

/// Remove [a, b). With `Scope::All` everything after `b` slides left.
/// Returns what was removed.
pub fn delete_range(p: &mut Project, a: f64, b: f64, scope: Scope) -> Clipboard {
    let (a, b) = (a.min(b), a.max(b));
    let removed = copy_range(p, a, b, scope);
    let ripple = scope == Scope::All;
    let len = b - a;
    for t in scope.tracks() {
        let old = std::mem::take(&mut p.track_mut(t).clips);
        let mut keep = Vec::new();
        for c in old {
            if c.end() <= a + EPS {
                keep.push(c);
                continue;
            }
            if c.start >= b - EPS {
                let mut c = c;
                if ripple {
                    c.start -= len;
                }
                keep.push(c);
                continue;
            }
            // Overlaps the range: keep the head and/or tail.
            let had_head = c.start < a - EPS;
            if had_head {
                if let Some(h) = piece(&c, c.start, a) {
                    keep.push(h);
                }
            }
            if c.end() > b + EPS {
                if let Some(mut tail) = piece(&c, b, c.end()) {
                    if had_head {
                        tail.id = 0; // given a fresh id below
                    }
                    if ripple {
                        tail.start -= len;
                    }
                    keep.push(tail);
                }
            }
        }
        for c in keep.iter_mut() {
            if c.id == 0 {
                c.id = p.new_id();
            }
        }
        let tr = p.track_mut(t);
        tr.clips = keep;
        tr.sort();
    }
    removed
}

/// Cut = copy + delete.
pub fn cut_range(p: &mut Project, a: f64, b: f64, scope: Scope) -> Clipboard {
    delete_range(p, a, b, scope)
}

/// Split every clip on the scoped tracks that crosses `t`.
pub fn split_at(p: &mut Project, t: f64, scope: Scope) {
    for tr in scope.tracks() {
        let old = std::mem::take(&mut p.track_mut(tr).clips);
        let mut out = Vec::new();
        for c in old {
            if c.start + MIN_LEN < t && t < c.end() - MIN_LEN {
                let left = piece(&c, c.start, t).unwrap();
                let mut right = piece(&c, t, c.end()).unwrap();
                right.id = p.new_id();
                out.push(left);
                out.push(right);
            } else {
                out.push(c);
            }
        }
        let track = p.track_mut(tr);
        track.clips = out;
        track.sort();
    }
}

/// Open a gap of `len` seconds at `at` on every track.
pub fn insert_gap(p: &mut Project, at: f64, len: f64) {
    split_at(p, at, Scope::All);
    for t in Project::all_tracks() {
        for c in p.track_mut(t).clips.iter_mut() {
            if c.start >= at - EPS {
                c.start += len;
            }
        }
    }
}

/// Paste at `at`, pushing later material right on every track.
pub fn paste(p: &mut Project, cb: &Clipboard, at: f64) -> Vec<u64> {
    if cb.is_empty() {
        return vec![];
    }
    insert_gap(p, at, cb.length);
    let mut ids = Vec::new();
    for (t, c) in &cb.items {
        let mut c = c.clone();
        c.id = p.new_id();
        c.start += at;
        ids.push(c.id);
        let tr = p.track_mut(*t);
        tr.clips.push(c);
        tr.sort();
    }
    ids
}

/// If `at` falls inside a clip on `track`, move it to that clip's nearer edge
/// (new material never splits a clip by accident).
pub fn snap_to_edge(p: &Project, track: TrackRef, at: f64) -> f64 {
    for c in &p.track(track).clips {
        if c.start < at && at < c.end() {
            return if at - c.start < c.end() - at {
                c.start
            } else {
                c.end()
            };
        }
    }
    at.max(0.0)
}

/// Is [a, b) empty on `track`?
pub fn is_free(p: &Project, track: TrackRef, a: f64, b: f64) -> bool {
    p.track(track)
        .clips
        .iter()
        .all(|c| c.end() <= a + EPS || c.start >= b - EPS)
}

/// Add a new clip at `at` ("Add clip/image" and drag-and-drop). If that spot
/// on the track is empty the clip just lands there. If something is in the
/// way, a gap the length of the clip opens on every track (so sync holds)
/// and the clip fills it.
pub fn add_clip(p: &mut Project, track: TrackRef, mut clip: Clip, at: f64) -> u64 {
    let at = snap_to_edge(p, track, at);
    if !is_free(p, track, at, at + clip.duration) {
        insert_gap(p, at, clip.duration);
    }
    clip.id = p.new_id();
    clip.start = at;
    let id = clip.id;
    let tr = p.track_mut(track);
    tr.clips.push(clip);
    tr.sort();
    id
}

/// Change a clip's length from its right edge. Everything after it on every
/// track moves along, so later sound stays with later pictures.
pub fn set_duration(p: &mut Project, id: u64, new_len: f64) -> Result<f64, String> {
    let (old_end, max, start) = match p.find(id) {
        Some((_, c)) => (c.end(), c.max_duration(), c.start),
        None => return Err(format!("no clip with id {id}")),
    };
    let len = new_len.clamp(MIN_LEN, max);
    let delta = (start + len) - old_end;
    for t in Project::all_tracks() {
        for c in p.track_mut(t).clips.iter_mut() {
            if c.id == id {
                c.duration = len;
            } else if c.start >= old_end - EPS {
                c.start += delta;
            }
        }
    }
    Ok(len)
}

/// Move one clip to a new start (used by audio sync). No ripple.
pub fn move_clip(p: &mut Project, id: u64, new_start: f64) -> Result<(), String> {
    let (t, c) = p.find_mut(id).ok_or(format!("no clip with id {id}"))?;
    c.start = new_start.max(0.0);
    // A clip moved before zero is trimmed at its head instead.
    if new_start < 0.0 {
        let trim = -new_start;
        if trim >= c.duration - MIN_LEN {
            return Err("that would move the whole clip before the start".into());
        }
        c.inpoint += trim;
        c.duration -= trim;
    }
    p.track_mut(t).sort();
    Ok(())
}

/// Remove a whole clip. Rippled on every track if `ripple`.
pub fn remove_clip(p: &mut Project, id: u64, ripple: bool) -> Result<Clip, String> {
    let (t, c) = p
        .find(id)
        .map(|(t, c)| (t, c.clone()))
        .ok_or(format!("no clip with id {id}"))?;
    if ripple {
        delete_range(p, c.start, c.end(), Scope::All);
    } else {
        p.track_mut(t).clips.retain(|x| x.id != id);
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::ClipKind;

    fn media(start: f64, dur: f64) -> Clip {
        Clip {
            id: 0,
            kind: ClipKind::Media {
                path: "/x.mov".into(),
                has_video: true,
                has_audio: true,
                src_w: 3840,
                src_h: 2160,
                src_duration: 100.0,
            },
            start,
            inpoint: 0.0,
            duration: dur,
            grade: Default::default(),
            desqueeze: Default::default(),
            volume: 1.0,
            muted: false,
        }
    }

    fn image(dur: f64) -> Clip {
        Clip {
            kind: ClipKind::Image {
                path: "/p.png".into(),
                src_w: 1000,
                src_h: 1000,
            },
            ..media(0.0, dur)
        }
    }

    fn proj() -> Project {
        let mut p = Project::default();
        let mut v = media(0.0, 10.0);
        v.id = p.new_id();
        p.video.clips.push(v);
        let mut a = media(0.0, 10.0);
        a.id = p.new_id();
        p.audio[0].clips.push(a);
        p
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn delete_middle_ripples_all_tracks() {
        let mut p = proj();
        let removed = delete_range(&mut p, 3.0, 5.0, Scope::All);
        assert_eq!(removed.items.len(), 2);
        for t in [TrackRef::Video, TrackRef::Audio(0)] {
            let c = &p.track(t).clips;
            assert_eq!(c.len(), 2);
            assert!(close(c[0].duration, 3.0));
            assert!(
                close(c[1].start, 3.0) && close(c[1].inpoint, 5.0) && close(c[1].duration, 5.0)
            );
            assert_ne!(c[0].id, c[1].id);
        }
        assert!(close(p.duration(), 8.0));
    }

    #[test]
    fn delete_one_track_leaves_gap() {
        let mut p = proj();
        delete_range(&mut p, 3.0, 5.0, Scope::One(TrackRef::Audio(0)));
        let a = &p.audio[0].clips;
        assert!(close(a[1].start, 5.0));
        assert_eq!(p.video.clips.len(), 1);
    }

    #[test]
    fn cut_and_paste_round_trip() {
        let mut p = proj();
        let cb = cut_range(&mut p, 2.0, 4.0, Scope::All);
        assert!(close(p.duration(), 8.0));
        paste(&mut p, &cb, 6.0);
        assert!(close(p.duration(), 10.0));
        // The pasted video piece shows source 2..4 at timeline 6..8.
        let v = p.video.clips.iter().find(|c| close(c.start, 6.0)).unwrap();
        assert!(close(v.inpoint, 2.0) && close(v.duration, 2.0));
    }

    #[test]
    fn add_image_opens_gap_and_snaps() {
        let mut p = proj();
        // Dropped at 4.0 inside the 0..10 clip: snaps to the nearer edge (0).
        let id = add_clip(&mut p, TrackRef::Video, image(3.0), 4.0);
        let (_, c) = p.find(id).unwrap();
        assert!(close(c.start, 0.0));
        assert!(close(p.video.clips[1].start, 3.0));
        assert!(close(p.audio[0].clips[0].start, 3.0));
    }

    #[test]
    fn adding_to_empty_track_does_not_ripple() {
        let mut p = proj();
        let id = add_clip(&mut p, TrackRef::Audio(2), media(0.0, 5.0), 1.0);
        assert!(close(p.find(id).unwrap().1.start, 1.0));
        assert!(close(p.video.clips[0].start, 0.0));
    }

    #[test]
    fn stretching_image_moves_later_material() {
        let mut p = proj();
        let id = add_clip(&mut p, TrackRef::Video, image(3.0), 10.0);
        let mut after = media(0.0, 2.0);
        after.id = p.new_id();
        after.start = 13.0;
        p.audio[1].clips.push(after);
        set_duration(&mut p, id, 6.0).unwrap();
        assert!(close(p.find(id).unwrap().1.duration, 6.0));
        assert!(close(p.audio[1].clips[0].start, 16.0));
        // Earlier material untouched.
        assert!(close(p.video.clips[0].start, 0.0));
    }

    #[test]
    fn media_cannot_stretch_past_source() {
        let mut p = proj();
        let id = p.video.clips[0].id;
        let got = set_duration(&mut p, id, 500.0).unwrap();
        assert!(close(got, 100.0));
    }

    #[test]
    fn move_before_zero_trims_head() {
        let mut p = proj();
        let id = p.audio[0].clips[0].id;
        move_clip(&mut p, id, -2.5).unwrap();
        let c = p.find(id).unwrap().1;
        assert!(close(c.start, 0.0) && close(c.inpoint, 2.5) && close(c.duration, 7.5));
    }

    #[test]
    fn split_then_remove_ripple() {
        let mut p = proj();
        split_at(&mut p, 4.0, Scope::All);
        assert_eq!(p.video.clips.len(), 2);
        let id = p.video.clips[1].id;
        remove_clip(&mut p, id, true).unwrap();
        assert!(close(p.duration(), 4.0));
    }
}
