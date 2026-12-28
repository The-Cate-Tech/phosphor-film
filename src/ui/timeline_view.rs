// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The timeline: drawn by hand with cairo so it can stay simple and fast.
//!
//! Mouse:
//!   * click or drag on the ruler: scrub (the GPU preview follows)
//!   * drag across lanes: choose a range (then Cut / Copy / Delete, or
//!     right-click it for speed, dubbing and more)
//!   * click a clip: select it (its settings open on the right)
//!   * drag a selected clip: move it; scenes change places
//!   * drag either end of a clip: trim it, or stretch a picture or title
//!   * right-click empty space: "Add clip/image…" (a gap opens and fills)
//!   * drop files, or a text from the Text panel, onto a lane
//!   * scroll: move along; Ctrl+scroll: zoom

use super::{App, Selection};
use crate::project::{Clip, ClipKind, Project, TrackRef};
use crate::theme::paint::{self, Rgb};
use gtk::prelude::*;
use gtk::{cairo, gdk, glib};
use std::cell::RefCell;
use std::rc::Rc;

pub const LABEL_W: f64 = 96.0;
pub const RULER_H: f64 = 26.0;
const HANDLE: f64 = 8.0;

/// The lanes in use, top to bottom, plus one spare of each sort so there is
/// always somewhere to drop the next thing.
fn lanes(p: &Project) -> Vec<(TrackRef, f64)> {
    let used = |t: TrackRef| !p.track(t).clips.is_empty();
    let mut v = Vec::new();
    for i in (0..crate::project::MAX_OVERLAYS as u8).rev() {
        if i == 0 || used(TrackRef::Overlay(i)) || used(TrackRef::Overlay(i - 1)) {
            v.push((TrackRef::Overlay(i), 34.0));
        }
    }
    v.push((TrackRef::Video, 62.0));
    let n = crate::project::MAX_AUDIO_TRACKS as u8;
    let last = (0..n).rev().find(|&i| used(TrackRef::Audio(i)));
    let show = last.map(|i| (i + 2).min(n)).unwrap_or(1).max(2);
    for i in 0..show {
        v.push((TrackRef::Audio(i), 38.0));
    }
    v.push((TrackRef::Narration, 44.0));
    v
}

const CAPTION_H: f64 = 26.0;

fn lanes_top(p: &Project) -> f64 {
    RULER_H
        + if p.captions.is_empty() {
            0.0
        } else {
            CAPTION_H
        }
}

pub fn total_height(p: &Project) -> f64 {
    lanes_top(p) + lanes(p).iter().map(|l| l.1).sum::<f64>()
}

/// Make room for the lanes the film has now.
pub fn resize(app: &App) {
    let h = total_height(&app.state.borrow().project) as i32;
    let area = &app.w().timeline;
    if area.content_height() != h {
        area.set_content_height(h);
    }
}

fn lane_rect(p: &Project, t: TrackRef) -> (f64, f64) {
    let mut y = lanes_top(p);
    for (lt, h) in lanes(p) {
        if lt == t {
            return (y, h);
        }
        y += h;
    }
    (y, 0.0)
}

fn lane_at(p: &Project, y: f64) -> Option<TrackRef> {
    let mut top = lanes_top(p);
    if y < top {
        return None;
    }
    for (t, h) in lanes(p) {
        if y < top + h {
            return Some(t);
        }
        top += h;
    }
    None
}

fn lane_under(app: &App, y: f64) -> Option<TrackRef> {
    lane_at(&app.state.borrow().project, y)
}

struct View {
    pps: f64,
    scroll: f64,
}

impl View {
    fn x(&self, t: f64) -> f64 {
        LABEL_W + (t - self.scroll) * self.pps
    }
    fn t(&self, x: f64) -> f64 {
        (self.scroll + (x - LABEL_W) / self.pps).max(0.0)
    }
}

fn view(app: &App) -> View {
    let s = app.state.borrow();
    View {
        pps: s.pps,
        scroll: s.scroll,
    }
}

fn clip_at(p: &Project, lane: TrackRef, t: f64) -> Option<Clip> {
    p.track(lane)
        .clips
        .iter()
        .find(|c| c.start <= t && t < c.end())
        .cloned()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    Start,
    End,
}

/// Is (x, y) on the end of a clip? Between two touching clips the pointer's
/// own side decides.
fn handle_at(app: &App, x: f64, y: f64) -> Option<(Clip, Edge)> {
    let v = view(app);
    let s = app.state.borrow();
    let lane = lane_at(&s.project, y)?;
    let mut best: Option<(f64, Clip, Edge)> = None;
    for c in &s.project.track(lane).clips {
        let (x0, x1) = (v.x(c.start), v.x(c.end()));
        // Short clips keep a middle to grab.
        let reach = HANDLE.min((x1 - x0) / 4.0);
        for (ex, e, inside) in [(x0, Edge::Start, x >= x0), (x1, Edge::End, x <= x1)] {
            let d = (ex - x).abs();
            let reach = if inside { reach } else { 3.0 };
            if d <= reach
                && best
                    .as_ref()
                    .is_none_or(|b| d < b.0 || (d == b.0 && inside))
            {
                best = Some((d, c.clone(), e));
            }
        }
    }
    best.map(|(_, c, e)| (c, e))
}

/// Pull a time onto the nearest clip edge or the playhead if it's within a
/// few pixels.
fn snap(app: &App, t: f64, ignore: Option<u64>) -> f64 {
    let s = app.state.borrow();
    let reach = 8.0 / s.pps;
    let mut best = s.project.canvas.snap(t);
    let mut near = reach;
    let mut consider = |x: f64| {
        if (x - t).abs() < near {
            near = (x - t).abs();
            best = x;
        }
    };
    consider(0.0);
    consider(s.playhead);
    for l in Project::all_tracks() {
        for c in &s.project.track(l).clips {
            if Some(c.id) != ignore {
                consider(c.start);
                consider(c.end());
            }
        }
    }
    best.max(0.0)
}

#[derive(Clone)]
enum Drag {
    None,
    Scrub,
    Trim {
        clip: Box<Clip>,
        edge: Edge,
    },
    Move {
        id: u64,
        /// Where in the clip it was picked up, seconds.
        grip: f64,
        x0: f64,
    },
    Select {
        x0: f64,
        lane: Option<TrackRef>,
    },
}

/// A clip being moved, drawn as an outline until it's let go.
#[derive(Clone, Copy, Debug)]
pub struct Ghost {
    pub id: u64,
    pub lane: TrackRef,
    pub start: f64,
}

pub fn attach(app: &Rc<App>) {
    let area = app.w().timeline.clone();
    let a = app.clone();
    area.set_draw_func(move |_, cr, w, h| {
        let _ = draw(&a, cr, w as f64, h as f64);
    });
    let a = app.clone();
    area.connect_resize(move |_, _, _| a.update_scroll_range());

    let drag_state = Rc::new(RefCell::new(Drag::None));
    let drag = gtk::GestureDrag::new();
    drag.set_button(1);
    {
        let a = app.clone();
        let ds = drag_state.clone();
        drag.connect_drag_begin(move |g, x, y| {
            a.w().timeline.grab_focus();
            let v = view(&a);
            let mode = if y < RULER_H {
                a.seek(v.t(x), false);
                Drag::Scrub
            } else if let Some((c, edge)) = handle_at(&a, x, y) {
                Drag::Trim {
                    clip: Box::new(c),
                    edge,
                }
            } else {
                let lane = lane_under(&a, y);
                let s = a.state.borrow();
                let hit = lane.and_then(|l| clip_at(&s.project, l, v.t(x)));
                match hit {
                    Some(c) if s.selected_clip == Some(c.id) => Drag::Move {
                        id: c.id,
                        grip: v.t(x) - c.start,
                        x0: x,
                    },
                    _ => Drag::Select { x0: x, lane },
                }
            };
            *ds.borrow_mut() = mode;
            let _ = g;
        });
    }
    {
        let a = app.clone();
        let ds = drag_state.clone();
        drag.connect_drag_update(move |g, dx, dy| {
            let Some((x0, y0)) = g.start_point() else {
                return;
            };
            let (x, y) = (x0 + dx, y0 + dy);
            let v = view(&a);
            match ds.borrow().clone() {
                Drag::Scrub => a.seek(v.t(x), false),
                Drag::Trim { clip, edge } => {
                    let frame = a.state.borrow().project.canvas.frame();
                    let t = snap(&a, v.t(x), Some(clip.id));
                    let len = match edge {
                        Edge::End => t - clip.start,
                        Edge::Start => clip.end() - t,
                    };
                    let most = match edge {
                        Edge::End => clip.max_duration(),
                        Edge::Start if clip.is_image() || clip.is_title() => f64::INFINITY,
                        Edge::Start => clip.duration + clip.inpoint / clip.speed(),
                    };
                    let len = len.clamp(frame, most.max(frame));
                    a.state.borrow_mut().trim_preview = Some((clip.id, edge, len));
                    a.w().timeline.queue_draw();
                }
                Drag::Move { id, grip, x0 } => {
                    if (x - x0).abs() > 4.0 || dy.abs() > 8.0 {
                        let Some(from) = a.state.borrow().project.find(id).map(|(t, _)| t) else {
                            return;
                        };
                        let lane = lane_under(&a, y).unwrap_or(from);
                        let start = snap(&a, (v.t(x) - grip).max(0.0), Some(id));
                        a.state.borrow_mut().ghost = Some(Ghost { id, lane, start });
                        a.w().timeline.queue_draw();
                    }
                }
                Drag::Select { x0, lane } => {
                    if (x - x0).abs() > 3.0 {
                        let scope = a.scope_for(lane);
                        let s0 = snap(&a, v.t(x0), None);
                        let s1 = snap(&a, v.t(x), None);
                        a.state.borrow_mut().selection = Some(Selection {
                            a: s0,
                            b: s1,
                            scope,
                        });
                        a.w().timeline.queue_draw();
                    }
                }
                Drag::None => {}
            }
        });
    }
    {
        let a = app.clone();
        let ds = drag_state.clone();
        drag.connect_drag_end(move |g_, dx, _dy| {
            let mode = std::mem::replace(&mut *ds.borrow_mut(), Drag::None);
            let v = view(&a);
            match mode {
                Drag::Scrub => {
                    let t = a.state.borrow().playhead;
                    a.seek(t, true);
                }
                Drag::Trim { clip, .. } => {
                    let p = a.state.borrow_mut().trim_preview.take();
                    if let Some((id, edge, len)) = p {
                        let r = a.edit(|pr| match edge {
                            Edge::End => crate::edit::set_duration(pr, id, len).map(|_| ()),
                            Edge::Start => crate::edit::trim_start(pr, id, clip.duration - len),
                        });
                        let now = a.state.borrow().project.find(id).map(|(_, c)| c.duration);
                        match (r, now) {
                            (Ok(()), Some(l)) => a.say(&format!("Now {l:.1} s long")),
                            (Err(e), _) => a.toast(&e),
                            _ => {}
                        }
                    } else {
                        // A click on the very end still selects the clip.
                        a.state.borrow_mut().selected_clip = Some(clip.id);
                        super::inspector::rebuild(&a);
                    }
                }
                Drag::Move { .. } => {
                    let g = a.state.borrow_mut().ghost.take();
                    let here = v.t(g_.start_point().map(|p| p.0).unwrap_or(0.0) + dx);
                    match g {
                        Some(g) => {
                            let from = a.state.borrow().project.find(g.id).map(|(t, _)| t);
                            // Scenes change places by where the pointer is.
                            let to = if from == Some(TrackRef::Video) && g.lane == TrackRef::Video {
                                here
                            } else {
                                g.start
                            };
                            let r = a.edit(|p| crate::edit::place_clip(p, g.id, g.lane, to));
                            if let Err(e) = r {
                                a.toast(&e);
                            }
                        }
                        None => a.seek(here, true),
                    }
                }
                Drag::Select { x0, lane } => {
                    if dx.abs() <= 3.0 {
                        // A click: select the clip under the pointer, move the playhead.
                        let t = v.t(x0);
                        let hit = lane.and_then(|l| clip_at(&a.state.borrow().project, l, t));
                        {
                            let mut s = a.state.borrow_mut();
                            s.selection = None;
                            s.selected_clip = hit.map(|c| c.id);
                        }
                        a.seek(t, true);
                        super::inspector::rebuild(&a);
                    }
                }
                Drag::None => {}
            }
            a.w().timeline.queue_draw();
        });
    }
    area.add_controller(drag);

    // Right-click menu.
    let click = gtk::GestureClick::new();
    click.set_button(3);
    {
        let a = app.clone();
        click.connect_pressed(move |_, _, x, y| context_menu(&a, x, y));
    }
    area.add_controller(click);

    // Hover: stretch cursor and handle glow.
    let motion = gtk::EventControllerMotion::new();
    {
        let a = app.clone();
        motion.connect_motion(move |_, x, y| {
            let cursor = if y < RULER_H {
                "pointer"
            } else if handle_at(&a, x, y).is_some() {
                "ew-resize"
            } else {
                let t = view(&a).t(x);
                let s = a.state.borrow();
                let over = lane_at(&s.project, y).and_then(|l| clip_at(&s.project, l, t));
                match over {
                    Some(c) if s.selected_clip == Some(c.id) => "grab",
                    _ => "default",
                }
            };
            a.w().timeline.set_cursor_from_name(Some(cursor));
            a.state.borrow_mut().hover = Some((x, y));
            a.w().timeline.queue_draw();
        });
        let a2 = app.clone();
        motion.connect_leave(move |_| {
            a2.state.borrow_mut().hover = None;
            a2.w().timeline.queue_draw();
        });
    }
    area.add_controller(motion);

    // Scroll and zoom.
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
    {
        let a = app.clone();
        scroll.connect_scroll(move |c, dx, dy| {
            let ctrl = c
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            let shift = c
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK);
            let on_names = a.state.borrow().hover.is_some_and(|(x, _)| x < LABEL_W);
            if shift || on_names {
                // Up and down the lanes when they don't all fit.
                return glib::Propagation::Proceed;
            }
            if ctrl {
                let around = a.state.borrow().hover.map(|(x, _)| view(&a).t(x));
                a.zoom(if dy < 0.0 { 1.25 } else { 0.8 }, around);
            } else {
                let adj = &a.w().hscroll;
                adj.set_value((adj.value() + (dx + dy) * adj.page_size() / 12.0).max(0.0));
            }
            glib::Propagation::Stop
        });
    }
    area.add_controller(scroll);

    // Drop files from the file manager.
    let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    {
        let a = app.clone();
        drop.connect_motion(move |_, x, y| {
            a.state.borrow_mut().hover = Some((x, y));
            a.w().timeline.queue_draw();
            gdk::DragAction::COPY
        });
        let a = app.clone();
        drop.connect_drop(move |_, value, x, y| {
            let Ok(list) = value.get::<gdk::FileList>() else {
                return false;
            };
            let paths: Vec<_> = list.files().iter().filter_map(|f| f.path()).collect();
            if paths.is_empty() {
                return false;
            }
            let lane = lane_under(&a, y).unwrap_or(TrackRef::Video);
            let t = view(&a).t(x);
            a.import(paths, lane, t);
            true
        });
    }
    area.add_controller(drop);

    // Texts dragged over from the Text panel ("title:3").
    let drop = gtk::DropTarget::new(String::static_type(), gdk::DragAction::COPY);
    {
        let a = app.clone();
        drop.connect_drop(move |_, value, x, _| {
            let Some(i) = value
                .get::<String>()
                .ok()
                .and_then(|s| s.strip_prefix("title:")?.parse::<usize>().ok())
            else {
                return false;
            };
            let Some((_, _, spec, _, secs)) = crate::titles::templates().into_iter().nth(i) else {
                return false;
            };
            a.add_title(spec, view(&a).t(x), secs);
            true
        });
    }
    area.add_controller(drop);

    // Keep `scroll` in state in sync with the scrollbar on startup.
    app.update_scroll_range();
}

fn context_menu(app: &Rc<App>, x: f64, y: f64) {
    let area = app.w().timeline.clone();
    let v = view(app);
    let t = v.t(x);
    if y < lanes_top(&app.state.borrow().project) && y >= RULER_H {
        // The captions strip: open the panel at that caption.
        super::tools::show(app, super::tools::Tool::Captions);
        app.seek(t, true);
        return;
    }
    let lane = lane_under(app, y).unwrap_or(TrackRef::Video);
    let hit = clip_at(&app.state.borrow().project, lane, t);
    let range = app
        .state
        .borrow()
        .selection
        .filter(|s| s.len() > 0.02 && t >= s.lo() && t <= s.hi());
    let pop = gtk::Popover::new();
    pop.set_parent(&area);
    pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    pop.set_has_arrow(true);
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let item = |label: &str, f: Box<dyn Fn()>| {
        let b = gtk::Button::with_label(label);
        b.add_css_class("flat");
        b.set_halign(gtk::Align::Fill);
        if let Some(l) = b.child().and_downcast::<gtk::Label>() {
            l.set_xalign(0.0);
        }
        let pop2 = pop.clone();
        b.connect_clicked(move |_| {
            pop2.popdown();
            f();
        });
        bx.append(&b);
    };
    if let Some(r) = range {
        let (ra, rb) = (r.lo(), r.hi());
        let head = gtk::Label::new(Some(&format!("Highlighted: {:.1} s", rb - ra)));
        head.add_css_class("heading");
        head.set_xalign(0.0);
        head.set_margin_start(8);
        bx.append(&head);
        // Speed, right here on the highlighted stretch.
        let sc = gtk::Scale::with_range(gtk::Orientation::Horizontal, 10.0, 400.0, 5.0);
        sc.set_value(100.0);
        sc.set_draw_value(true);
        sc.set_value_pos(gtk::PositionType::Right);
        sc.set_format_value_func(|_, v| format!("{v:.0}%"));
        sc.set_width_request(230);
        for m in [25.0, 50.0, 100.0, 200.0] {
            sc.add_mark(m, gtk::PositionType::Bottom, None);
        }
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.set_margin_start(8);
        row.set_margin_end(8);
        let l = gtk::Label::new(Some("Speed"));
        let go = gtk::Button::with_label("Set");
        go.set_tooltip_text(Some(
            "Slow motion or fast forward for this stretch, sound included",
        ));
        go.set_valign(gtk::Align::Center);
        row.append(&l);
        row.append(&sc);
        row.append(&go);
        bx.append(&row);
        let (a, pop2) = (app.clone(), pop.clone());
        go.connect_clicked(move |_| {
            pop2.popdown();
            let v = sc.value() / 100.0;
            match a.edit(|p| crate::edit::set_speed_range(p, ra, rb, v)) {
                Ok(_) => {
                    a.state.borrow_mut().selection = None;
                    a.toast(&format!("That stretch now plays at {:.0}%", v * 100.0));
                }
                Err(e) => a.toast(&e),
            }
            a.w().timeline.queue_draw();
        });
        for (name, op) in [
            ("Cut", super::RangeOp::Cut),
            ("Copy", super::RangeOp::Copy),
            ("Delete and close the space", super::RangeOp::Delete),
        ] {
            let a = app.clone();
            item(name, Box::new(move || a.range_op(op)));
        }
        let a = app.clone();
        item(
            "Dub over this (record a new voice)",
            Box::new(move || a.dub(ra, rb)),
        );
        let a = app.clone();
        item(
            "Silence the camera sound here",
            Box::new(move || {
                a.edit(|p| crate::edit::silence_range(p, ra, rb));
            }),
        );
        let a = app.clone();
        item(
            "Export only this part…",
            Box::new(move || super::dialogs::export_range(&a, true)),
        );
        bx.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    }
    if let Some(c) = hit.clone().filter(|_| range.is_none()) {
        let head = gtk::Label::new(Some(&c.name()));
        head.add_css_class("heading");
        head.set_xalign(0.0);
        head.set_margin_start(8);
        head.set_margin_bottom(4);
        bx.append(&head);
        let a = app.clone();
        let id = c.id;
        item(
            "Settings for this clip",
            Box::new(move || {
                a.state.borrow_mut().selected_clip = Some(id);
                super::inspector::rebuild(&a);
                a.w().timeline.queue_draw();
            }),
        );
        if super::media_path(&c).is_some() && lane != TrackRef::Video {
            let a = app.clone();
            item(
                "Sync to camera sound (find the clap)",
                Box::new(move || a.sync_clip(id, true)),
            );
        }
        if c.is_image() || c.is_title() {
            let a = app.clone();
            let d = c.duration;
            item(
                "Make it 2 seconds longer",
                Box::new(move || {
                    let _ = a.edit(|p| crate::edit::set_duration(p, id, d + 2.0));
                }),
            );
        }
        if lane == TrackRef::Video && super::media_path(&c).is_some() && !c.muted {
            let a = app.clone();
            item(
                "Separate the sound onto its own track",
                Box::new(move || match a.edit(|p| crate::edit::detach_sound(p, id)) {
                    Ok(new) => {
                        a.state.borrow_mut().selected_clip = Some(new);
                        a.refresh_all();
                    }
                    Err(e) => a.toast(&e),
                }),
            );
        }
        if lane == TrackRef::Video {
            let a = app.clone();
            item(
                "Put it over the picture (overlay)",
                Box::new(move || {
                    let r = a.edit(|p| {
                        let at = p.find(id).map(|(_, c)| c.start).unwrap_or(0.0);
                        crate::edit::place_clip(p, id, TrackRef::Overlay(0), at)
                    });
                    if let Err(e) = r {
                        a.toast(&e);
                    }
                }),
            );
        }
        let a = app.clone();
        item(
            if lane == TrackRef::Video {
                "Delete clip and close the gap"
            } else {
                "Delete"
            },
            Box::new(move || {
                let _ = a.edit(|p| crate::edit::remove_clip(p, id, true));
            }),
        );
        if lane == TrackRef::Video {
            let a = app.clone();
            item(
                "Delete clip, leave a gap",
                Box::new(move || {
                    let _ = a.edit(|p| crate::edit::remove_clip(p, id, false));
                }),
            );
        }
        bx.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    }
    {
        let a = app.clone();
        let label = match lane {
            TrackRef::Video => "Add clip/image here…",
            TrackRef::Overlay(_) => "Add a clip or logo over the picture…",
            _ => "Add sound here…",
        };
        item(
            label,
            Box::new(move || super::dialogs::pick_media(&a, lane, t)),
        );
    }
    if lane == TrackRef::Video && hit.is_none() {
        let gap = {
            let s = app.state.borrow();
            let before = s
                .project
                .video
                .clips
                .iter()
                .filter(|c| c.end() <= t)
                .map(|c| c.end())
                .fold(0.0, f64::max);
            s.project
                .video
                .clips
                .iter()
                .filter(|c| c.start > t)
                .map(|c| c.start)
                .reduce(f64::min)
                .map(|n| (before, n))
        };
        if let Some((ga, gb)) = gap {
            let a = app.clone();
            item(
                "Close this empty space",
                Box::new(move || {
                    a.edit(|p| crate::edit::delete_range(p, ga, gb, crate::edit::Scope::All));
                }),
            );
        }
    }
    if lane == TrackRef::Video {
        let a = app.clone();
        item(
            "Add title card here",
            Box::new(move || {
                a.add_title(crate::titles::TitleSpec::default(), t, 5.0);
            }),
        );
        let a = app.clone();
        item(
            "Add credits here",
            Box::new(move || {
                a.add_title(
                    crate::titles::TitleSpec::credits(
                        "Directed by\nYour Name\n\nMade with\nPhosphor Film",
                    ),
                    t,
                    12.0,
                );
            }),
        );
    }
    if !app.state.borrow().clipboard.is_empty() {
        let a = app.clone();
        item(
            "Paste here",
            Box::new(move || {
                a.state.borrow_mut().playhead = t;
                a.paste_at_playhead();
            }),
        );
    }
    pop.set_child(Some(&bx));
    pop.connect_closed(|p| p.unparent());
    pop.popup();
}

// ---------------------------------------------------------------- drawing

fn set(cr: &cairo::Context, c: Rgb, a: f64) {
    cr.set_source_rgba(c.0, c.1, c.2, a);
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
    cr.arc(
        x + r,
        y + h - r,
        r,
        std::f64::consts::FRAC_PI_2,
        std::f64::consts::PI,
    );
    cr.arc(
        x + r,
        y + r,
        r,
        std::f64::consts::PI,
        1.5 * std::f64::consts::PI,
    );
    cr.close_path();
}

fn text(cr: &cairo::Context, s: &str, x: f64, y: f64, size: f64, c: Rgb, bold: bool) {
    cr.select_font_face(
        "Inter",
        cairo::FontSlant::Normal,
        if bold {
            cairo::FontWeight::Bold
        } else {
            cairo::FontWeight::Normal
        },
    );
    cr.set_font_size(size);
    set(cr, c, 1.0);
    cr.move_to(x, y);
    let _ = cr.show_text(s);
}

fn tick_step(pps: f64) -> f64 {
    for s in [
        0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0,
    ] {
        if s * pps >= 80.0 {
            return s;
        }
    }
    3600.0
}

fn mmss(t: f64) -> String {
    let s = t.round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else if t.fract().abs() > 0.01 && t < 60.0 {
        format!("{t:.1}s")
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn draw(app: &Rc<App>, cr: &cairo::Context, w: f64, h: f64) -> Result<(), cairo::Error> {
    let v = view(app);
    let s = app.state.borrow();
    set(cr, paint::BG, 1.0);
    cr.paint()?;

    let all_h = total_height(&s.project);
    // Lanes.
    for (i, (t, lh)) in lanes(&s.project).into_iter().enumerate() {
        let (y, _) = lane_rect(&s.project, t);
        set(
            cr,
            if i % 2 == 0 {
                paint::LANE
            } else {
                paint::LANE_ALT
            },
            1.0,
        );
        cr.rectangle(0.0, y, w, lh);
        cr.fill()?;
        set(cr, paint::EDGE, 1.0);
        cr.rectangle(0.0, y + lh - 1.0, w, 1.0);
        cr.fill()?;
    }

    // Clips.
    cr.save()?;
    cr.rectangle(LABEL_W, RULER_H, w - LABEL_W, h - RULER_H);
    cr.clip();
    // Captions strip.
    if !s.project.captions.is_empty() {
        for c in &s.project.captions {
            let (x0, x1) = (v.x(c.start), v.x(c.end));
            if x1 < LABEL_W || x0 > w {
                continue;
            }
            rounded(
                cr,
                x0 + 0.5,
                RULER_H + 3.0,
                (x1 - x0 - 1.0).max(2.0),
                CAPTION_H - 6.0,
                4.0,
            );
            set(cr, paint::SELECT, 1.0);
            cr.fill_preserve()?;
            set(cr, paint::ACCENT, 0.5);
            cr.set_line_width(1.0);
            cr.stroke()?;
            cr.save()?;
            cr.rectangle(x0 + 3.0, RULER_H, (x1 - x0 - 6.0).max(0.0), CAPTION_H);
            cr.clip();
            text(
                cr,
                &c.text.replace('\n', " "),
                x0 + 6.0,
                RULER_H + 17.0,
                10.5,
                paint::TEXT,
                false,
            );
            cr.restore()?;
        }
    }
    for t in Project::all_tracks() {
        let (y, lh) = lane_rect(&s.project, t);
        if lh == 0.0 {
            continue;
        }
        let track = s.project.track(t);
        for c in &track.clips {
            let (from, to) = match s.trim_preview {
                Some((id, Edge::End, len)) if id == c.id => (c.start, c.start + len),
                Some((id, Edge::Start, len)) if id == c.id => (c.end() - len, c.end()),
                _ => (c.start, c.end()),
            };
            let x0 = v.x(from);
            let x1 = v.x(to);
            if x1 < LABEL_W || x0 > w {
                continue;
            }
            let (fill, edge) = match (&c.kind, t) {
                (ClipKind::Title(_), _) => (paint::TITLE, paint::GREEN),
                (ClipKind::Image { .. }, _) => (paint::IMAGE, paint::AMBER),
                (_, TrackRef::Narration) => (paint::NARRATION, paint::RED),
                (_, TrackRef::Video) => (paint::VIDEO, paint::ACCENT),
                _ => (paint::AUDIO, paint::GREEN),
            };
            let selected = s.selected_clip == Some(c.id);
            rounded(
                cr,
                x0 + 1.0,
                y + 4.0,
                (x1 - x0 - 2.0).max(2.0),
                lh - 8.0,
                5.0,
            );
            set(cr, fill, if track.muted || c.muted { 0.45 } else { 1.0 });
            cr.fill_preserve()?;
            set(cr, edge, if selected { 1.0 } else { 0.55 });
            cr.set_line_width(if selected { 2.0 } else { 1.0 });
            cr.stroke()?;
            // Waveform for anything with sound.
            if let ClipKind::Media {
                path,
                has_audio: true,
                ..
            } = &c.kind
            {
                drop_borrow_waveform(app, path, c, cr, &v, y, lh, t == TrackRef::Video)?;
            }
            // The picture it starts with.
            let tx = if lh > 50.0 {
                draw_thumb(app, &s, c, cr, (x0, x1, y, lh))?
            } else {
                x0
            };
            // Label.
            cr.save()?;
            cr.rectangle(x0 + 4.0, y, (x1 - x0 - 8.0).max(0.0), lh);
            cr.clip();
            let prefix = match &c.kind {
                ClipKind::Title(tt) if tt.kind == crate::titles::TitleKind::Credits => "Credits · ",
                ClipKind::Title(_) => "Title · ",
                ClipKind::Image { .. } => "Picture · ",
                _ => "",
            };
            text(
                cr,
                &format!("{prefix}{}", c.name()),
                tx + 8.0,
                y + 18.0,
                11.5,
                paint::TEXT,
                selected,
            );
            if let Some((id, _, len)) = s.trim_preview.filter(|p| p.0 == c.id) {
                let _ = id;
                text(
                    cr,
                    &format!("{len:.2} s"),
                    tx + 8.0,
                    y + lh - 10.0,
                    12.0,
                    paint::PHOSPHOR,
                    true,
                );
            } else {
                let tags = tags_of(c);
                if !tags.is_empty() && lh > 50.0 {
                    text(
                        cr,
                        &tags.join(" · "),
                        tx + 8.0,
                        y + 33.0,
                        10.0,
                        paint::DIM,
                        false,
                    );
                }
            }
            cr.restore()?;
            // How this scene comes in over the one before.
            if let Some(k) = c.fx.transition {
                let prev_end = track
                    .clips
                    .iter()
                    .filter(|p| p.start < c.start)
                    .map(|p| p.end())
                    .fold(0.0, f64::max);
                let xe = v.x(prev_end);
                if xe > x0 {
                    set(cr, paint::AMBER, 0.28);
                    cr.rectangle(x0, y + 4.0, xe - x0, lh - 8.0);
                    cr.fill()?;
                    set(cr, paint::AMBER, 0.95);
                    cr.set_line_width(1.5);
                    cr.move_to(x0, y + lh - 4.0);
                    cr.line_to(xe, y + 4.0);
                    cr.stroke()?;
                    if xe - x0 > 60.0 {
                        text(
                            cr,
                            k.label(),
                            x0 + 4.0,
                            y + lh - 8.0,
                            9.5,
                            paint::AMBER,
                            false,
                        );
                    }
                }
            }
            // Grips on both ends when the pointer is over the clip.
            let near = s
                .hover
                .filter(|&(hx, hy)| hx >= x0 - 3.0 && hx <= x1 + 3.0 && hy >= y && hy < y + lh)
                .map(|h| h.0);
            if (near.is_some() || selected) && x1 - x0 > 24.0 {
                for gx in [x0 + 2.0, x1 - 6.0] {
                    let hot = near.is_some_and(|hx| (hx - gx - 2.0).abs() <= HANDLE);
                    rounded(cr, gx, y + lh / 2.0 - 11.0, 4.0, 22.0, 2.0);
                    set(cr, paint::PHOSPHOR, if hot { 1.0 } else { 0.45 });
                    cr.fill()?;
                }
            }
        }
    }

    // A clip on the move.
    if let Some(g) = s.ghost {
        if let Some((_, c)) = s.project.find(g.id) {
            let (y, lh) = lane_rect(&s.project, g.lane);
            let x = v.x(g.start);
            rounded(cr, x, y + 3.0, (c.duration * v.pps).max(3.0), lh - 6.0, 5.0);
            set(cr, paint::PHOSPHOR, 0.18);
            cr.fill_preserve()?;
            set(cr, paint::PHOSPHOR, 0.95);
            cr.set_line_width(2.0);
            cr.stroke()?;
        }
    }

    // Live narration take.
    if let Some(r) = &s.recorder {
        let (y, lh) = lane_rect(&s.project, TrackRef::Narration);
        let x0 = v.x(r.start_at);
        let head = r.head.unwrap_or(r.elapsed());
        let x1 = v.x(r.start_at + r.elapsed() - head);
        rounded(cr, x0, y + 4.0, (x1 - x0).max(2.0), lh - 8.0, 5.0);
        set(cr, paint::RED, 0.25);
        cr.fill()?;
        let mid = y + lh / 2.0;
        set(cr, paint::RED, 0.95);
        for (i, db) in s.live_levels.iter().enumerate() {
            let x = v.x(r.start_at + i as f64 * 0.05 - head);
            if x < x0 {
                continue;
            }
            let a = crate::narration::meter_fraction(*db) * (lh / 2.0 - 6.0);
            cr.rectangle(x, mid - a, (0.05 * v.pps).max(1.0), a * 2.0);
        }
        cr.fill()?;
        text(cr, "REC", x0 + 6.0, y + 16.0, 11.0, paint::RED, true);
    }

    // Selection.
    if let Some(sel) = s.selection {
        let x0 = v.x(sel.lo());
        let x1 = v.x(sel.hi());
        let (ya, yb) = match sel.scope {
            crate::edit::Scope::All => (RULER_H, all_h),
            crate::edit::Scope::One(t) => {
                let (y, lh) = lane_rect(&s.project, t);
                (y, y + lh)
            }
        };
        set(cr, paint::ACCENT, 0.16);
        cr.rectangle(x0, ya, x1 - x0, yb - ya);
        cr.fill()?;
        set(cr, paint::ACCENT, 0.9);
        cr.rectangle(x0, ya, 1.5, yb - ya);
        cr.rectangle(x1 - 1.5, ya, 1.5, yb - ya);
        cr.fill()?;
        text(
            cr,
            &format!("{:.2} s selected", sel.len()),
            x0 + 6.0,
            ya + 14.0,
            11.0,
            paint::ACCENT,
            true,
        );
    }

    // Flash over newly added material.
    if let Some((a0, a1, when)) = s.flash {
        let age = when.elapsed().as_secs_f64();
        if age < 0.9 {
            set(cr, paint::PHOSPHOR, 0.35 * (1.0 - age / 0.9));
            cr.rectangle(v.x(a0), RULER_H, v.x(a1) - v.x(a0), all_h - RULER_H);
            cr.fill()?;
        }
    }

    // Empty-project steps.
    if s.project.duration() <= 0.0 {
        let cx = LABEL_W + 40.0;
        let steps = [
            "1   Drag your videos, sound or pictures here (or press Add media)",
            "2   Drag across the timeline to pick a range, then Cut, Copy or Delete",
            "3   Click a scene, then Text, Effects or Transitions on the left",
            "4   Press Silver Screen Export when it looks right",
        ];
        for (i, st) in steps.iter().enumerate() {
            text(
                cr,
                st,
                cx,
                RULER_H + 40.0 + i as f64 * 26.0,
                14.0,
                if i == 0 { paint::PHOSPHOR } else { paint::DIM },
                i == 0,
            );
        }
    }
    cr.restore()?;

    // Ruler.
    set(cr, paint::RULER, 1.0);
    cr.rectangle(0.0, 0.0, w, RULER_H);
    cr.fill()?;
    let step = tick_step(v.pps);
    let mut t = (v.scroll / step).floor() * step;
    while v.x(t) < w {
        let x = v.x(t);
        if x >= LABEL_W {
            set(cr, paint::EDGE, 1.0);
            cr.rectangle(x, RULER_H - 9.0, 1.0, 9.0);
            cr.fill()?;
            text(cr, &mmss(t), x + 4.0, 16.0, 10.5, paint::DIM, false);
            let minor = step / 5.0;
            for k in 1..5 {
                let mx = v.x(t + minor * k as f64);
                set(cr, paint::EDGE, 0.7);
                cr.rectangle(mx, RULER_H - 4.0, 1.0, 4.0);
                cr.fill()?;
            }
        }
        t += step;
    }

    // Lane labels (drawn last so clips slide under them).
    set(cr, paint::RULER, 1.0);
    cr.rectangle(0.0, 0.0, LABEL_W, h);
    cr.fill()?;
    if !s.project.captions.is_empty() {
        text(
            cr,
            "Captions",
            10.0,
            RULER_H + 17.0,
            11.0,
            paint::DIM,
            false,
        );
    }
    for (t, lh) in lanes(&s.project) {
        let (y, _) = lane_rect(&s.project, t);
        let track = s.project.track(t);
        let c = if track.muted { paint::DIM } else { paint::TEXT };
        text(
            cr,
            &t.label(),
            10.0,
            y + lh / 2.0 + 4.0,
            12.0,
            c,
            t == TrackRef::Video,
        );
        if t == TrackRef::Narration && s.recorder.is_some() {
            text(
                cr,
                "recording",
                10.0,
                y + lh / 2.0 + 18.0,
                10.0,
                paint::RED,
                false,
            );
        }
        set(cr, paint::EDGE, 1.0);
        cr.rectangle(0.0, y + lh - 1.0, LABEL_W, 1.0);
        cr.fill()?;
    }
    set(cr, paint::EDGE, 1.0);
    cr.rectangle(LABEL_W - 1.0, 0.0, 1.0, h);
    cr.fill()?;
    text(cr, "PF", 12.0, 19.0, 13.0, paint::PHOSPHOR, true);

    // Playhead.
    let px = v.x(s.playhead);
    if px >= LABEL_W && px <= w {
        set(cr, paint::PHOSPHOR, 0.95);
        cr.rectangle(px - 0.75, 0.0, 1.5, h);
        cr.fill()?;
        cr.move_to(px - 6.0, 0.0);
        cr.line_to(px + 6.0, 0.0);
        cr.line_to(px, 9.0);
        cr.close_path();
        cr.fill()?;
    }
    Ok(())
}

/// What's been done to a clip, in a few words.
fn tags_of(c: &Clip) -> Vec<String> {
    let mut t = Vec::new();
    if c.speed() != 1.0 {
        t.push(format!("{:.0}% speed", c.speed() * 100.0));
    }
    if c.grade.lut.is_some() {
        t.push("LUT".into());
    }
    if c.grade.key.is_some() {
        t.push("green screen".into());
    }
    if c.grade.style != crate::grade::Style::None {
        t.push(c.grade.style.label().to_string());
    } else if !c.grade.is_neutral() && c.grade.lut.is_none() && c.grade.key.is_none() {
        t.push("graded".into());
    }
    if c.desqueeze.factor > 1.0 {
        t.push(crate::desqueeze::times(c.desqueeze.factor));
    }
    if c.fx.spatial.is_active() || c.fx.motion != crate::fx::Motion::None {
        t.push("effects".into());
    }
    if c.muted {
        t.push("muted".into());
    }
    t
}

/// A decoded picture as something cairo can draw.
pub fn thumb_surface(s: &crate::media::Still) -> Option<cairo::ImageSurface> {
    let (w, h) = (s.width as usize, s.height as usize);
    let mut out = cairo::ImageSurface::create(cairo::Format::Rgb24, w as i32, h as i32).ok()?;
    let stride = out.stride() as usize;
    {
        let mut d = out.data().ok()?;
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let p = u32::from_be_bytes([0, s.rgb[i], s.rgb[i + 1], s.rgb[i + 2]]);
                d[y * stride + x * 4..][..4].copy_from_slice(&p.to_ne_bytes());
            }
        }
    }
    Some(out)
}

/// The first picture of a scene, at its left end. Returns where the label
/// can start.
fn draw_thumb(
    app: &Rc<App>,
    s: &super::State,
    c: &Clip,
    cr: &cairo::Context,
    (x0, x1, y, lh): (f64, f64, f64, f64),
) -> Result<f64, cairo::Error> {
    let path = match &c.kind {
        ClipKind::Media {
            path,
            has_video: true,
            ..
        }
        | ClipKind::Image { path, .. } => path,
        _ => return Ok(x0),
    };
    let key = (path.clone(), (c.inpoint * 2.0).round() as u64);
    let pic = match s.thumbs.get(&key) {
        Some(Some(p)) => p,
        Some(None) => return Ok(x0),
        None => {
            let a = app.clone();
            glib::idle_add_local_once(move || a.thumb(key));
            return Ok(x0);
        }
    };
    let h = lh - 12.0;
    let (pw, ph) = (pic.width() as f64, pic.height() as f64);
    // Shown the way the film shows it: desqueezed.
    let (dw, dh) = match c.desqueeze.direction {
        crate::desqueeze::Direction::StretchWidth => (pw * c.desqueeze.factor, ph),
        crate::desqueeze::Direction::SquashHeight => (pw, ph / c.desqueeze.factor),
    };
    let w = (h * dw / dh).clamp(16.0, h * 2.0);
    // A short scene keeps its name instead.
    if x1 - x0 < w + 30.0 {
        return Ok(x0);
    }
    let scale = (w / dw).max(h / dh);
    cr.save()?;
    rounded(cr, x0 + 3.0, y + 6.0, w, h, 4.0);
    cr.clip();
    cr.translate(
        x0 + 3.0 + (w - dw * scale) / 2.0,
        y + 6.0 + (h - dh * scale) / 2.0,
    );
    cr.scale(dw * scale / pw, dh * scale / ph);
    cr.set_source_surface(pic, 0.0, 0.0)?;
    cr.paint()?;
    cr.restore()?;
    Ok(x0 + w)
}

/// Draw a clip's waveform. Borrows the app's waveform cache, asking for it
/// to be computed if it isn't yet.
#[allow(clippy::too_many_arguments)]
fn drop_borrow_waveform(
    app: &Rc<App>,
    path: &str,
    c: &Clip,
    cr: &cairo::Context,
    v: &View,
    y: f64,
    lh: f64,
    lower_third: bool,
) -> Result<(), cairo::Error> {
    let peaks = {
        let s = app.state.try_borrow();
        match s {
            Ok(s) => s.waveforms.get(path).cloned(),
            Err(_) => None,
        }
    };
    let peaks = match peaks {
        Some(p) => p,
        None => {
            let a = app.clone();
            let p = path.to_string();
            glib::idle_add_local_once(move || {
                let _ = a.waveform(&p);
            });
            return Ok(());
        }
    };
    let (top, height) = if lower_third {
        (y + lh * 0.55, lh * 0.38)
    } else {
        (y + 6.0, lh - 12.0)
    };
    let mid = top + height / 2.0;
    set(cr, paint::GREEN, 0.55);
    let x0 = v.x(c.start).max(LABEL_W);
    let x1 = v.x(c.end());
    let mut x = x0;
    while x < x1 {
        let t = (v.t(x) - c.start) * c.speed() + c.inpoint;
        let i = (t * 100.0) as usize;
        if let Some(&pk) = peaks.get(i) {
            let a = (pk as f64).min(1.0) * height / 2.0;
            cr.rectangle(x, mid - a, 1.0, (a * 2.0).max(1.0));
        }
        x += 2.0;
    }
    cr.fill()
}
