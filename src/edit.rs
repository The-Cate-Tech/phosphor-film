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
    p.inpoint = c.inpoint + (s - c.start) * c.speed();
    p.start = s;
    p.duration = e - s;
    // A cut edge is a hard cut: fades and transitions belong to the
    // clip's own ends, not to the new ones.
    if s > c.start + EPS {
        p.fx.fade_in = 0.0;
        p.fx.sound_fade_in = 0.0;
        p.fx.transition = None;
        p.fx.spatial.flash = false;
    }
    if e < c.end() - EPS {
        p.fx.fade_out = 0.0;
        p.fx.sound_fade_out = 0.0;
    }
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
    if ripple {
        crate::captions::delete_range(&mut p.captions, a, b);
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
    crate::captions::shift(&mut p.captions, at, len);
}

/// Everything (every track, and captions) starting at or after `at` moves.
fn shift_from(p: &mut Project, at: f64, by: f64, except: u64) {
    for t in Project::all_tracks() {
        for c in p.track_mut(t).clips.iter_mut() {
            if c.id != except && c.start >= at - EPS {
                c.start = (c.start + by).max(0.0);
            }
        }
    }
    crate::captions::shift(&mut p.captions, at, by);
}

/// Where a change to clip `id`'s length pushes later material from: the
/// next clip on the same track (it may overlap this one in a transition),
/// or this clip's end.
fn ripple_point(p: &Project, track: TrackRef, id: u64) -> f64 {
    let clips = &p.track(track).clips;
    let i = clips.iter().position(|c| c.id == id).unwrap_or(0);
    let end = clips.get(i).map(|c| c.end()).unwrap_or(0.0);
    clips.get(i + 1).map(|n| n.start.min(end)).unwrap_or(end)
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
    let mut track = track;
    let mut at = snap_to_edge(p, track, at);
    if !is_free(p, track, at, at + clip.duration) {
        if track == TrackRef::Video {
            insert_gap(p, at, clip.duration);
        } else {
            // Labels, music and effects never push the film apart: use a
            // free neighbouring track, else the first free spot after.
            let siblings: Vec<TrackRef> = Project::all_tracks()
                .into_iter()
                .filter(|t| {
                    matches!(
                        (t, track),
                        (TrackRef::Audio(_), TrackRef::Audio(_))
                            | (TrackRef::Overlay(_), TrackRef::Overlay(_))
                    )
                })
                .collect();
            if let Some(t) = siblings
                .into_iter()
                .find(|&t| is_free(p, t, at, at + clip.duration))
            {
                track = t;
            } else {
                while let Some(e) = p
                    .track(track)
                    .clips
                    .iter()
                    .filter(|c| c.end() > at + EPS && c.start < at + clip.duration - EPS)
                    .map(|c| c.end())
                    .reduce(f64::max)
                {
                    at = e;
                }
            }
        }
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
    let (track, old, max, start) = match p.find(id) {
        Some((t, c)) => (t, c.duration, c.max_duration(), c.start),
        None => return Err(format!("no clip with id {id}")),
    };
    if !new_len.is_finite() {
        return Err("that isn't a length".into());
    }
    let mut len = new_len.clamp(MIN_LEN, max.max(MIN_LEN));
    if track == TrackRef::Video {
        let from = ripple_point(p, track, id);
        let others = from.max(start + EPS * 2.0);
        shift_from(p, others, len - old, id);
    } else if let Some(next) = p
        .track(track)
        .clips
        .iter()
        .filter(|c| c.id != id && c.start >= start + old - EPS)
        .map(|c| c.start)
        .reduce(f64::min)
    {
        // Sound and overlays never move the film: they stop at their neighbour.
        len = len.min(next - start).max(MIN_LEN);
    }
    if let Some((_, c)) = p.find_mut(id) {
        c.duration = len;
    }
    Ok(len)
}

/// Trim (or restore) a clip's beginning by `by` timeline seconds. On the
/// Video track later material closes up; elsewhere the clip's start moves.
pub fn trim_start(p: &mut Project, id: u64, by: f64) -> Result<(), String> {
    let (track, c) = p
        .find(id)
        .map(|(t, c)| (t, c.clone()))
        .ok_or(format!("no clip with id {id}"))?;
    let media = matches!(c.kind, crate::project::ClipKind::Media { .. });
    let lo = if media {
        -c.inpoint / c.speed()
    } else {
        f64::NEG_INFINITY
    };
    let mut by = by.max(lo).min(c.duration - MIN_LEN);
    if track != TrackRef::Video {
        let prev_end = p
            .track(track)
            .clips
            .iter()
            .filter(|o| o.id != id && o.end() <= c.start + EPS)
            .map(|o| o.end())
            .fold(0.0, f64::max);
        by = by.max(prev_end - c.start);
    }
    if track == TrackRef::Video {
        let from = ripple_point(p, track, id);
        shift_from(p, from.max(c.start + EPS * 2.0), -by, id);
    }
    if let Some((_, c)) = p.find_mut(id) {
        if media {
            c.inpoint = (c.inpoint + by * c.speed()).max(0.0);
        }
        c.duration -= by;
        if track != TrackRef::Video {
            c.start += by;
        }
    }
    Ok(())
}

/// Play a clip faster or slower. The same footage takes more or less time.
pub fn set_speed(p: &mut Project, id: u64, speed: f64) -> Result<f64, String> {
    let (track, c) = p
        .find(id)
        .map(|(t, c)| (t, c.clone()))
        .ok_or(format!("no clip with id {id}"))?;
    if !matches!(c.kind, crate::project::ClipKind::Media { .. }) {
        return Err("pictures and titles don't have a speed: stretch them instead".into());
    }
    if !speed.is_finite() {
        return Err("that isn't a speed".into());
    }
    // Fast enough to leave at least one frame, never less.
    let speed = speed
        .min(c.duration * c.speed() / MIN_LEN)
        .clamp(crate::fx::MIN_SPEED, crate::fx::MAX_SPEED);
    let len = c.duration * c.speed() / speed;
    if track == TrackRef::Video {
        let from = ripple_point(p, track, id);
        shift_from(p, from.max(c.start + EPS * 2.0), len - c.duration, id);
    }
    if let Some((_, c)) = p.find_mut(id) {
        c.fx.speed = speed;
        c.duration = len;
    }
    // A slowed-down sound may now reach its neighbour: stop there.
    if track != TrackRef::Video {
        set_duration(p, id, len)?;
    }
    Ok(len)
}

/// Change the speed of a highlighted stretch of the film.
pub fn set_speed_range(p: &mut Project, a: f64, b: f64, speed: f64) -> Result<usize, String> {
    let (a, b) = (a.min(b), a.max(b));
    split_at(p, a, Scope::One(TrackRef::Video));
    split_at(p, b, Scope::One(TrackRef::Video));
    let ids: Vec<u64> = p
        .video
        .clips
        .iter()
        .filter(|c| c.start >= a - EPS && c.end() <= b + EPS)
        .filter(|c| matches!(c.kind, crate::project::ClipKind::Media { .. }))
        .map(|c| c.id)
        .collect();
    if ids.is_empty() {
        return Err("there's no footage in that stretch".into());
    }
    for id in &ids {
        set_speed(p, *id, speed)?;
    }
    Ok(ids.len())
}

/// Bring clip `id` in over the one before it. The two overlap for `secs`,
/// so everything from this clip on moves earlier by that much.
pub fn set_transition(
    p: &mut Project,
    id: u64,
    kind: Option<crate::fx::TransitionKind>,
    secs: f64,
) -> Result<f64, String> {
    let i = p
        .video
        .clips
        .iter()
        .position(|c| c.id == id)
        .ok_or("transitions go between clips on the Video track")?;
    if i == 0 {
        return Err("there's no clip before this one to come in over (use Fade in instead)".into());
    }
    let prev = &p.video.clips[i - 1];
    let cur = &p.video.clips[i];
    let now = prev.end() - cur.start;
    if now < -0.05 {
        return Err("close the gap between the two clips first".into());
    }
    // Never more than half of either clip, or two transitions could collide.
    let want = if kind.is_some() {
        secs.max(0.1)
            .min(prev.duration / 2.0)
            .min(cur.duration / 2.0)
    } else {
        0.0
    };
    let at = cur.start;
    shift_from(p, at, now - want, 0);
    p.video.clips[i].fx.transition = kind;
    Ok(want)
}

/// Tidy up after an edit: scenes may only overlap where a transition joins
/// them, and never by more than half of either one.
pub fn normalize(p: &mut Project) {
    whole_frames(p);
    for i in 0..p.video.clips.len() {
        if i == 0 {
            p.video.clips[0].fx.transition = None;
            continue;
        }
        let (a, b) = (&p.video.clips[i - 1], &p.video.clips[i]);
        let over = a.end() - b.start;
        let most = a.duration.min(b.duration) / 2.0;
        if over <= 1e-3 {
            p.video.clips[i].fx.transition = None;
            if over > 0.0 {
                shift_from(p, p.video.clips[i].start, over, p.video.clips[i - 1].id);
            }
            continue;
        }
        if over > most + EPS {
            let (at, keep) = (b.start, a.id);
            shift_from(p, at, over - most, keep);
        }
        if p.video.clips[i].fx.transition.is_none() {
            p.video.clips[i].fx.transition = Some(crate::fx::TransitionKind::Crossfade);
        }
    }
    whole_frames(p);
    for t in Project::all_tracks() {
        if t != TrackRef::Video {
            separate(p, t);
        }
    }
}

/// Scenes on the main track last a whole number of the film's frames and
/// begin on one. Without this, scenes that touch can end up a sliver of a
/// frame apart, and that sliver is drawn as a black frame at the cut.
/// Lengths are rounded down, never past the end of the footage; whatever
/// comes later follows along, so sound stays with its picture.
pub fn whole_frames(p: &mut Project) {
    let fps = p.canvas.fps();
    if !(fps > 0.0 && fps.is_finite()) {
        return;
    }
    // Up, so a transition never grows past the half of a scene it may take.
    let near = |t: f64| (t * fps - 1e-3).ceil().max(0.0) / fps;
    p.video.sort();
    for i in 0..p.video.clips.len() {
        let c = &p.video.clips[i];
        let (id, start) = (c.id, c.start);
        let moved = near(start) - start;
        if moved.abs() > 1e-9 {
            shift_from(p, start, moved, u64::MAX);
        }
        let c = &mut p.video.clips[i];
        // Exactly on the grid, so rounding never adds up.
        c.start = near(c.start);
        let len = ((c.duration * fps + 1e-3).floor().max(1.0)) / fps;
        let less = c.duration - len;
        c.duration = len;
        if less > 1e-9 {
            if let Some(next) = p.video.clips.get(i + 1).map(|n| n.start) {
                shift_from(p, next, -less, id);
            }
        }
    }
}

/// Closing up scenes can pull a later sound or label onto one that is still
/// going. It moves to a free lane of the same sort; if there is none, the
/// earlier one ends where it begins.
fn separate(p: &mut Project, t: TrackRef) {
    p.track_mut(t).sort();
    let mut i = 1;
    while i < p.track(t).clips.len() {
        let (a, b) = (&p.track(t).clips[i - 1], &p.track(t).clips[i]);
        let (a_start, b_start, b_end) = (a.start, b.start, b.end());
        if a.end() <= b_start + EPS {
            // A hair's overlap from rounding still upsets the engine.
            if a.end() > b_start {
                let len = b_start - a_start;
                p.track_mut(t).clips[i - 1].duration = len.max(MIN_LEN);
            }
            i += 1;
            continue;
        }
        let same_sort = |x: TrackRef| {
            matches!(
                (x, t),
                (TrackRef::Audio(_), TrackRef::Audio(_))
                    | (TrackRef::Overlay(_), TrackRef::Overlay(_))
            )
        };
        let free = Project::all_tracks()
            .into_iter()
            .find(|&x| x != t && same_sort(x) && is_free(p, x, b_start, b_end));
        if let Some(x) = free {
            let c = p.track_mut(t).clips.remove(i);
            p.track_mut(x).clips.push(c);
            p.track_mut(x).sort();
        } else if b_start - a_start >= MIN_LEN {
            p.track_mut(t).clips[i - 1].duration = b_start - a_start;
            i += 1;
        } else {
            let end = p.track(t).clips[i - 1].end();
            p.track_mut(t).clips[i].start = end;
            p.track_mut(t).sort();
        }
    }
}

/// Close every empty space on the Video track.
pub fn close_gaps(p: &mut Project) -> usize {
    let mut n = 0;
    let mut at = 0.0;
    for i in 0..p.video.clips.len() {
        let gap = p.video.clips[i].start - at;
        if gap > 1e-3 {
            shift_from(p, p.video.clips[i].start, -gap, 0);
            n += 1;
        }
        at = p.video.clips[i].end().max(at);
    }
    n
}

/// Put a scene somewhere else in the order. Labels, sounds and captions
/// that sit inside a scene travel with it; music running under several
/// scenes stays where it is.
pub fn move_scene(p: &mut Project, id: u64, to: f64) -> Result<(), String> {
    let from = p
        .video
        .clips
        .iter()
        .position(|c| c.id == id)
        .ok_or(format!("no scene with id {id}"))?;
    let mut order: Vec<usize> = (0..p.video.clips.len()).filter(|&i| i != from).collect();
    let slot = order
        .iter()
        .position(|&i| to < p.video.clips[i].start + p.video.clips[i].duration / 2.0)
        .unwrap_or(order.len());
    if slot == from {
        return Ok(());
    }
    order.insert(slot, from);
    let old: Vec<(f64, f64)> = p.video.clips.iter().map(|c| (c.start, c.end())).collect();
    let gap = |i: usize| {
        if i == 0 {
            old[0].0
        } else {
            old[i].0 - old[i - 1].1
        }
    };
    let mut start = vec![0.0; old.len()];
    let mut t = old[0].0;
    for (k, &i) in order.iter().enumerate() {
        // A spacing only survives between two scenes that are still neighbours.
        let kept = k > 0 && order[k - 1] + 1 == i;
        if kept {
            t = (t + gap(i)).max(start[order[k - 1]] + MIN_LEN);
        } else {
            p.video.clips[i].fx.transition = None;
        }
        start[i] = t;
        t += old[i].1 - old[i].0;
    }
    let host = |s: f64, e: f64| {
        (0..old.len())
            .rev()
            .find(|&i| s >= old[i].0 - EPS && s < old[i].1 - EPS && e <= old[i].1 + 0.05)
    };
    for tr in Project::all_tracks() {
        if tr == TrackRef::Video {
            continue;
        }
        for c in p.track_mut(tr).clips.iter_mut() {
            if let Some(i) = host(c.start, c.end()) {
                c.start += start[i] - old[i].0;
            }
        }
        p.track_mut(tr).sort();
    }
    for c in p.captions.iter_mut() {
        if let Some(i) = host(c.start, c.end) {
            let by = start[i] - old[i].0;
            c.start += by;
            c.end += by;
        }
    }
    p.captions.sort_by(|a, b| a.start.total_cmp(&b.start));
    for (i, c) in p.video.clips.iter_mut().enumerate() {
        c.start = start[i];
    }
    p.video.sort();
    Ok(())
}

/// Put a sound, label or overlay somewhere else, on this lane or another of
/// the same sort. If something is in the way it takes the nearest free spot
/// (`add_clip`'s rules).
pub fn place_clip(p: &mut Project, id: u64, to: TrackRef, start: f64) -> Result<(), String> {
    let (from, c) = p
        .find(id)
        .map(|(t, c)| (t, c.clone()))
        .ok_or(format!("no clip with id {id}"))?;
    let picture = |t: TrackRef| matches!(t, TrackRef::Video | TrackRef::Overlay(_));
    let sound_only = matches!(
        c.kind,
        crate::project::ClipKind::Media {
            has_video: false,
            ..
        }
    );
    if picture(to) && sound_only {
        return Err("sound goes on a sound track".into());
    }
    if !picture(to) && !sound_only {
        return Err("pictures go on the Video or Overlay tracks".into());
    }
    if from == TrackRef::Video && to == TrackRef::Video {
        return move_scene(p, id, start);
    }
    if from == TrackRef::Video {
        // Lifting a scene off the film closes the space it leaves.
        let (a, len) = (c.start, c.duration);
        p.video.clips.retain(|x| x.id != id);
        shift_from(p, a + EPS * 2.0, -len, 0);
    } else {
        p.track_mut(from).clips.retain(|x| x.id != id);
    }
    let mut c = c;
    c.fx.transition = None;
    let new = add_clip(p, to, c, start.max(0.0));
    if let Some((_, c)) = p.find_mut(new) {
        c.id = id;
    }
    Ok(())
}

/// Give a clip's own sound its own clip on a sound track.
pub fn detach_sound(p: &mut Project, id: u64) -> Result<u64, String> {
    let c = p
        .find(id)
        .map(|(_, c)| c.clone())
        .ok_or(format!("no clip with id {id}"))?;
    let crate::project::ClipKind::Media {
        path,
        has_video: true,
        has_audio: true,
        src_duration,
        ..
    } = c.kind.clone()
    else {
        return Err("this clip has no picture and sound to separate".into());
    };
    if c.muted {
        return Err("this clip's sound is already off".into());
    }
    let free = (0..crate::project::MAX_AUDIO_TRACKS as u8)
        .map(TrackRef::Audio)
        .find(|&t| is_free(p, t, c.start, c.end()))
        .ok_or("all four sound tracks are busy here")?;
    let mut a = c.clone();
    a.kind = crate::project::ClipKind::Media {
        path,
        has_video: false,
        has_audio: true,
        src_w: 0,
        src_h: 0,
        src_duration,
    };
    a.id = p.new_id();
    let new = a.id;
    p.track_mut(free).clips.push(a);
    p.track_mut(free).sort();
    if let Some((_, c)) = p.find_mut(id) {
        c.muted = true;
    }
    Ok(new)
}

/// Silence the film's own sound in [a, b) so a new voice can go over it.
pub fn silence_range(p: &mut Project, a: f64, b: f64) -> usize {
    let (a, b) = (a.min(b), a.max(b));
    split_at(p, a, Scope::One(TrackRef::Video));
    split_at(p, b, Scope::One(TrackRef::Video));
    let mut n = 0;
    for c in p
        .video
        .clips
        .iter_mut()
        .filter(|c| c.start >= a - EPS && c.end() <= b + EPS)
    {
        c.muted = true;
        n += 1;
    }
    n
}

/// The film cut down to one stretch, starting at zero ("export just this").
pub fn only_range(p: &Project, a: f64, b: f64) -> Project {
    let mut p = p.clone();
    let end = p.duration();
    let (a, b) = (a.min(b).max(0.0), a.max(b));
    if b < end {
        delete_range(&mut p, b, end + 1.0, Scope::All);
    }
    if a > 0.0 {
        delete_range(&mut p, 0.0, a, Scope::All);
    }
    normalize(&mut p);
    p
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
        c.inpoint += trim * c.speed();
        c.duration -= trim;
    }
    p.track_mut(t).sort();
    Ok(())
}

/// Remove a whole clip. `ripple` closes the gap, on every track, but only
/// for scenes: taking out a song or a label never cuts the film.
pub fn remove_clip(p: &mut Project, id: u64, ripple: bool) -> Result<Clip, String> {
    let (t, c) = p
        .find(id)
        .map(|(t, c)| (t, c.clone()))
        .ok_or(format!("no clip with id {id}"))?;
    if ripple && t == TrackRef::Video {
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
            fx: Default::default(),
        }
    }

    #[test]
    fn deleting_a_song_leaves_the_film_alone() {
        let mut p = Project::default();
        add_clip(&mut p, TrackRef::Video, media(0.0, 10.0), 0.0);
        let song = add_clip(&mut p, TrackRef::Audio(0), media(0.0, 3.0), 2.0);
        remove_clip(&mut p, song, true).unwrap();
        assert_eq!(p.video.clips.len(), 1);
        assert!((p.video.end() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn placing_never_stacks_or_loses_a_clip() {
        let mut p = Project::default();
        let v = add_clip(&mut p, TrackRef::Video, media(0.0, 4.0), 0.0);
        let w = add_clip(&mut p, TrackRef::Video, media(0.0, 6.0), 4.0);
        let mut song = media(0.0, 3.0);
        if let ClipKind::Media { has_video, .. } = &mut song.kind {
            *has_video = false;
        }
        let a = add_clip(&mut p, TrackRef::Audio(0), song.clone(), 0.0);
        let b = add_clip(&mut p, TrackRef::Audio(0), song, 5.0);
        place_clip(&mut p, b, TrackRef::Audio(0), 1.0).unwrap();
        let (ta, tb) = (p.find(a).unwrap().0, p.find(b).unwrap().0);
        assert_ne!(ta, tb, "it moved to a free lane");
        assert!(place_clip(&mut p, a, TrackRef::Video, 0.0).is_err());
        assert!(place_clip(&mut p, v, TrackRef::Audio(1), 0.0).is_err());
        // Lift the first scene over the second.
        place_clip(&mut p, v, TrackRef::Overlay(0), 1.0).unwrap();
        assert_eq!(p.video.clips.len(), 1);
        assert_eq!(p.find(w).unwrap().1.start, 0.0);
        assert_eq!(p.find(v).unwrap().0, TrackRef::Overlay(0));
        assert_eq!(p.find(v).unwrap().1.start, 1.0);
    }

    #[test]
    fn scenes_fit_whole_frames() {
        let mut p = Project::default();
        p.canvas.fps_num = 24;
        p.canvas.fps_den = 1;
        // Sound a little longer than the picture, as cameras write it.
        for i in 0..5 {
            add_clip(&mut p, TrackRef::Video, media(0.0, 2.12), i as f64 * 2.12);
        }
        let mut tone = media(0.0, 1.0);
        if let ClipKind::Media { has_video, .. } = &mut tone.kind {
            *has_video = false;
        }
        // Lined up with something inside the fourth scene.
        let t = add_clip(&mut p, TrackRef::Audio(0), tone, 3.0 * 2.12 + 0.5);
        normalize(&mut p);
        for (i, c) in p.video.clips.iter().enumerate() {
            assert!((c.start * 24.0 - (i * 50) as f64).abs() < 1e-9);
            assert!((c.duration - 50.0 / 24.0).abs() < 1e-9);
        }
        let gap = p.find(t).unwrap().1.start - p.video.clips[3].start;
        assert!((gap - 0.5).abs() < 1e-9, "sound stays with its picture");
        let same = p.clone();
        normalize(&mut p);
        assert_eq!(p, same);
    }

    #[test]
    fn only_range_keeps_the_middle() {
        let mut p = Project::default();
        add_clip(&mut p, TrackRef::Video, media(0.0, 10.0), 0.0);
        let q = only_range(&p, 3.0, 5.0);
        assert!((q.duration() - 2.0).abs() < p.canvas.frame());
        assert!((q.video.clips[0].inpoint - 3.0).abs() < 1e-6);
        assert_eq!(q.video.clips[0].start, 0.0);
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

    fn film(lens: &[f64]) -> (Project, Vec<u64>) {
        let mut p = Project::default();
        let mut at = 0.0;
        let ids = lens
            .iter()
            .map(|&l| {
                let id = add_clip(&mut p, TrackRef::Video, media(0.0, l), at);
                at += l;
                id
            })
            .collect();
        (p, ids)
    }
    fn starts(p: &Project) -> Vec<f64> {
        p.video
            .clips
            .iter()
            .map(|c| (c.start * 1000.0).round() / 1000.0)
            .collect()
    }

    #[test]
    fn trimming_music_or_a_label_never_moves_the_film() {
        let (mut p, _) = film(&[5.0, 5.0]);
        let m = add_clip(&mut p, TrackRef::Audio(0), media(0.0, 3.0), 0.0);
        set_duration(&mut p, m, 1.0).unwrap();
        assert_eq!(starts(&p), vec![0.0, 5.0]);
        let l = add_clip(&mut p, TrackRef::Overlay(0), image(3.0), 1.0);
        let l2 = add_clip(&mut p, TrackRef::Overlay(0), image(3.0), 1.0);
        assert_eq!(p.find(l).unwrap().0, TrackRef::Overlay(0));
        assert_eq!(p.find(l2).unwrap().0, TrackRef::Overlay(1));
        assert_eq!(starts(&p), vec![0.0, 5.0]);
        // Sound stops at its neighbour instead of running over it.
        let n = add_clip(&mut p, TrackRef::Audio(0), media(0.0, 2.0), 2.0);
        assert_eq!(p.find(n).unwrap().0, TrackRef::Audio(0));
        assert_eq!(set_duration(&mut p, m, 50.0).unwrap(), 2.0);
    }

    #[test]
    fn slow_motion_on_a_highlight() {
        let (mut p, _) = film(&[10.0]);
        p.captions.push(crate::captions::Caption {
            start: 8.0,
            end: 9.0,
            text: "x".into(),
        });
        assert_eq!(set_speed_range(&mut p, 4.0, 6.0, 0.5).unwrap(), 1);
        let c = &p.video.clips;
        assert_eq!(starts(&p), vec![0.0, 4.0, 8.0]);
        assert!(close(c[1].inpoint, 4.0) && close(c[1].duration, 4.0));
        assert!(close(c[2].inpoint, 6.0) && close(c[2].duration, 4.0));
        assert!(close(p.captions[0].start, 10.0));
        // Splitting slowed footage lands on the right frame.
        split_at(&mut p, 6.0, Scope::All);
        assert!(close(p.video.clips[2].inpoint, 5.0));
        // And back again.
        let ids: Vec<u64> = p.video.clips.iter().map(|c| c.id).collect();
        for id in ids {
            set_speed(&mut p, id, 1.0).unwrap();
        }
        assert!(close(p.duration(), 10.0));
    }

    #[test]
    fn transitions_overlap_and_undo_cleanly() {
        use crate::fx::TransitionKind::*;
        let (mut p, ids) = film(&[4.0, 4.0, 1.0]);
        assert!(set_transition(&mut p, ids[0], Some(Crossfade), 1.0).is_err());
        assert_eq!(
            set_transition(&mut p, ids[1], Some(Crossfade), 1.0).unwrap(),
            1.0
        );
        assert_eq!(starts(&p), vec![0.0, 3.0, 7.0]);
        assert_eq!(
            set_transition(&mut p, ids[2], Some(Push), 5.0).unwrap(),
            0.5
        );
        assert_eq!(starts(&p), vec![0.0, 3.0, 6.5]);
        // Changing the length keeps the following clips right behind.
        set_duration(&mut p, ids[0], 6.0).unwrap();
        assert_eq!(starts(&p), vec![0.0, 5.0, 8.5]);
        set_transition(&mut p, ids[1], None, 0.0).unwrap();
        set_transition(&mut p, ids[2], None, 0.0).unwrap();
        assert_eq!(starts(&p), vec![0.0, 6.0, 10.0]);
    }

    #[test]
    fn rearranging_carries_labels_but_not_music() {
        let (mut p, ids) = film(&[4.0, 3.0, 2.0]);
        let label = add_clip(&mut p, TrackRef::Overlay(0), image(1.0), 5.0);
        let music = add_clip(&mut p, TrackRef::Audio(0), media(0.0, 9.0), 0.0);
        move_scene(&mut p, ids[1], 0.0).unwrap();
        let order: Vec<u64> = p.video.clips.iter().map(|c| c.id).collect();
        assert_eq!(order, vec![ids[1], ids[0], ids[2]]);
        assert_eq!(starts(&p), vec![0.0, 3.0, 7.0]);
        assert!(close(p.find(label).unwrap().1.start, 1.0));
        assert!(close(p.find(music).unwrap().1.start, 0.0));
        move_scene(&mut p, ids[1], 100.0).unwrap();
        assert_eq!(p.video.clips[2].id, ids[1]);
    }

    #[test]
    fn trimming_the_start() {
        let (mut p, ids) = film(&[4.0, 4.0]);
        trim_start(&mut p, ids[0], 1.0).unwrap();
        assert_eq!(starts(&p), vec![0.0, 3.0]);
        assert!(close(p.video.clips[0].inpoint, 1.0));
        trim_start(&mut p, ids[0], -99.0).unwrap();
        assert!(close(p.video.clips[0].inpoint, 0.0) && close(p.video.clips[1].start, 4.0));
        let a = add_clip(&mut p, TrackRef::Audio(0), media(0.0, 4.0), 2.0);
        trim_start(&mut p, a, 1.0).unwrap();
        assert!(close(p.find(a).unwrap().1.start, 3.0));
        assert_eq!(starts(&p), vec![0.0, 4.0]);
    }

    #[test]
    fn gaps_and_sound() {
        let (mut p, ids) = film(&[4.0, 4.0]);
        remove_clip(&mut p, ids[0], false).unwrap();
        assert_eq!(close_gaps(&mut p), 1);
        assert_eq!(starts(&p), vec![0.0]);
        let a = detach_sound(&mut p, ids[1]).unwrap();
        assert!(p.video.clips[0].muted);
        assert!(!p.find(a).unwrap().1.muted);
        assert!(detach_sound(&mut p, ids[1]).is_err());
        assert_eq!(silence_range(&mut p, 1.0, 2.0), 1);
    }

    /// Thousands of random edits: nothing may panic, go negative, lose its
    /// source range, share an id, or fail to save and load.
    #[test]
    fn random_edits_never_break_the_project() {
        let mut r: u64 = 0x9E3779B97F4A7C15;
        let mut next = |n: u64| {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            r % n
        };
        for _ in 0..60 {
            let (mut p, _) = film(&[4.0, 3.0, 6.0]);
            let mut cb = Clipboard::default();
            for step in 0..60 {
                let d = p.duration().max(1.0);
                let a = next(1000) as f64 / 1000.0 * d;
                let b = next(1000) as f64 / 1000.0 * d;
                let tracks = Project::all_tracks();
                let tr = tracks[next(tracks.len() as u64) as usize];
                let ids: Vec<u64> = tracks
                    .iter()
                    .flat_map(|&t| p.track(t).clips.iter().map(|c| c.id))
                    .collect();
                let id = if ids.is_empty() {
                    0
                } else {
                    ids[next(ids.len() as u64) as usize]
                };
                let what = next(17);
                match what {
                    0 => {
                        cb = delete_range(
                            &mut p,
                            a,
                            b,
                            if next(2) == 0 {
                                Scope::All
                            } else {
                                Scope::One(tr)
                            },
                        )
                    }
                    1 => cb = copy_range(&p, a, b, Scope::All),
                    2 if p.duration() < 200.0 => {
                        paste(&mut p, &cb, a);
                    }
                    3 => split_at(&mut p, a, Scope::All),
                    4 => {
                        add_clip(&mut p, tr, media(0.0, 0.5 + b.min(8.0)), a);
                    }
                    5 => {
                        add_clip(&mut p, tr, image(1.0 + b.min(5.0)), a);
                    }
                    6 => {
                        let _ = set_duration(&mut p, id, b);
                    }
                    7 => {
                        let _ = trim_start(&mut p, id, a - b);
                    }
                    8 => {
                        let _ = set_speed(&mut p, id, 0.05 + b);
                    }
                    9 => {
                        let _ = set_speed_range(&mut p, a, b, 0.5);
                    }
                    10 | 11 => {
                        let k = crate::fx::TransitionKind::ALL[next(6) as usize];
                        let _ = set_transition(
                            &mut p,
                            id,
                            if next(3) > 0 { Some(k) } else { None },
                            1.0,
                        );
                    }
                    12 => {
                        close_gaps(&mut p);
                    }
                    13 | 14 => {
                        let _ = move_scene(&mut p, id, a);
                    }
                    15 => {
                        let _ = detach_sound(&mut p, id);
                    }
                    _ => {
                        let _ = move_clip(&mut p, id, a - 1.0);
                    }
                }
                normalize(&mut p);
                for w in p.video.clips.windows(2) {
                    let over = w[0].end() - w[1].start;
                    assert!(
                        over <= w[0].duration.min(w[1].duration) / 2.0 + 1e-3,
                        "op {what} step {step}: overlap {over}"
                    );
                }
                let mut seen = std::collections::HashSet::new();
                for t in Project::all_tracks() {
                    if t != TrackRef::Video {
                        for w in p.track(t).clips.windows(2) {
                            assert!(
                                w[0].end() <= w[1].start + 1e-9,
                                "op {what} step {step}: two clips at once on {}",
                                t.label()
                            );
                        }
                    }
                    for c in &p.track(t).clips {
                        assert!(
                            c.start.is_finite() && c.start >= -1e-6,
                            "op {what} step {step}: start {}",
                            c.start
                        );
                        assert!(
                            c.duration >= MIN_LEN - 1e-6 && c.duration.is_finite(),
                            "op {what}: length {}",
                            c.duration
                        );
                        assert!(c.id != 0 && seen.insert(c.id), "op {what}: id {}", c.id);
                        if let ClipKind::Media { src_duration, .. } = c.kind {
                            assert!(c.inpoint >= -1e-6, "op {what}: inpoint {}", c.inpoint);
                            assert!(
                                c.inpoint + c.duration * c.speed() <= src_duration + 1e-3,
                                "op {what}: past the end of the file"
                            );
                        }
                    }
                }
                assert!(p
                    .captions
                    .iter()
                    .all(|c| c.start >= 0.0 && c.end >= c.start));
            }
            let s = serde_json::to_string(&p).unwrap();
            serde_json::from_str::<Project>(&s).unwrap();
        }
    }
}
