// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The timeline: drawn by hand with cairo so it can stay simple and fast.
//!
//! Mouse:
//!   * click or drag on the ruler: scrub (the GPU preview follows)
//!   * drag across lanes: choose a range (then Cut / Copy / Delete / Paste)
//!   * click a clip: select it (its settings open on the right)
//!   * drag a picture's or title's right edge: stretch how long it shows
//!   * right-click empty space: "Add clip/image…" (a gap opens and fills)
//!   * drop files from the file manager onto a lane
//!   * scroll: move along; Ctrl+scroll: zoom

use super::{App, Selection};
use crate::project::{Clip, ClipKind, Project, TrackRef};
use crate::theme::paint::{self, Rgb};
use gtk::prelude::*;
use gtk::{cairo, gdk, glib};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

pub const LABEL_W: f64 = 96.0;
pub const RULER_H: f64 = 28.0;
const HANDLE: f64 = 8.0;

fn lanes() -> Vec<(TrackRef, f64)> {
    let mut v = vec![(TrackRef::Video, 72.0)];
    for i in 0..crate::project::MAX_AUDIO_TRACKS as u8 {
        v.push((TrackRef::Audio(i), 44.0));
    }
    v.push((TrackRef::Narration, 54.0));
    v
}

pub fn total_height() -> f64 {
    RULER_H + lanes().iter().map(|l| l.1).sum::<f64>()
}

fn lane_rect(t: TrackRef) -> (f64, f64) {
    let mut y = RULER_H;
    for (lt, h) in lanes() {
        if lt == t {
            return (y, h);
        }
        y += h;
    }
    (y, 0.0)
}

fn lane_at(y: f64) -> Option<TrackRef> {
    if y < RULER_H {
        return None;
    }
    let mut top = RULER_H;
    for (t, h) in lanes() {
        if y >= top && y < top + h {
            return Some(t);
        }
        top += h;
    }
    None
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

/// Is (x, y) on the stretch handle of a picture/title? Returns the clip.
fn handle_at(app: &App, x: f64, y: f64) -> Option<Clip> {
    let lane = lane_at(y)?;
    if lane != TrackRef::Video {
        return None;
    }
    let v = view(app);
    let s = app.state.borrow();
    s.project
        .video
        .clips
        .iter()
        .find(|c| (c.is_image() || c.is_title()) && (v.x(c.end()) - x).abs() <= HANDLE)
        .cloned()
}

#[derive(Clone)]
enum Drag {
    None,
    Scrub,
    Stretch {
        id: u64,
        start: f64,
    },
    Select {
        x0: f64,
        y0: f64,
        lane: Option<TrackRef>,
    },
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
            let mode = if y < RULER_H {
                let t = view(&a).t(x);
                a.seek(t, false);
                Drag::Scrub
            } else if let Some(c) = handle_at(&a, x, y) {
                Drag::Stretch {
                    id: c.id,
                    start: c.start,
                }
            } else {
                Drag::Select {
                    x0: x,
                    y0: y,
                    lane: lane_at(y),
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
            let (x, _y) = (x0 + dx, y0 + dy);
            let v = view(&a);
            match ds.borrow().clone() {
                Drag::Scrub => a.seek(v.t(x), false),
                Drag::Stretch { id, start } => {
                    let snap = a.state.borrow().project.canvas.frame();
                    let len = ((v.t(x) - start) / snap).round() * snap;
                    a.state.borrow_mut().stretch_preview = Some((id, len.max(snap)));
                    a.w().timeline.queue_draw();
                }
                Drag::Select { x0, lane, .. } => {
                    if (x - x0).abs() > 3.0 {
                        let scope = a.scope_for(lane);
                        let snap = a.state.borrow().project.canvas.frame();
                        let s0 = (v.t(x0) / snap).round() * snap;
                        let s1 = (v.t(x) / snap).round() * snap;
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
        drag.connect_drag_end(move |g, dx, _dy| {
            let mode = std::mem::replace(&mut *ds.borrow_mut(), Drag::None);
            let v = view(&a);
            match mode {
                Drag::Scrub => {
                    let t = a.state.borrow().playhead;
                    a.seek(t, true);
                }
                Drag::Stretch { id, .. } => {
                    let p = a.state.borrow_mut().stretch_preview.take();
                    if let Some((_, len)) = p {
                        match a.edit(|pr| crate::edit::set_duration(pr, id, len)) {
                            Ok(l) => a.toast(&format!("Now {:.1} s long", l)),
                            Err(e) => a.toast(&e),
                        }
                    }
                }
                Drag::Select { x0, y0, lane } => {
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
                    let _ = (y0, g);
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
            let cursor = if handle_at(&a, x, y).is_some() {
                "ew-resize"
            } else if y < RULER_H {
                "pointer"
            } else {
                "default"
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
            let lane = lane_at(y).unwrap_or(TrackRef::Video);
            let t = view(&a).t(x);
            a.import(paths, lane, t);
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
    let lane = lane_at(y).unwrap_or(TrackRef::Video);
    let hit = clip_at(&app.state.borrow().project, lane, t);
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
    if let Some(c) = hit.clone() {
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
        let a = app.clone();
        item(
            "Delete clip and close the gap",
            Box::new(move || {
                let _ = a.edit(|p| crate::edit::remove_clip(p, id, true));
            }),
        );
        let a = app.clone();
        item(
            "Delete clip, leave a gap",
            Box::new(move || {
                let _ = a.edit(|p| crate::edit::remove_clip(p, id, false));
            }),
        );
        bx.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    }
    {
        let a = app.clone();
        let label = if lane == TrackRef::Video {
            "Add clip/image here…"
        } else {
            "Add sound here…"
        };
        item(
            label,
            Box::new(move || super::dialogs::pick_media(&a, lane, t)),
        );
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

    // Lanes.
    for (i, (t, lh)) in lanes().into_iter().enumerate() {
        let (y, _) = lane_rect(t);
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
    for t in Project::all_tracks() {
        let (y, lh) = lane_rect(t);
        let track = s.project.track(t);
        for c in &track.clips {
            let dur = match s.stretch_preview {
                Some((id, len)) if id == c.id => len,
                _ => c.duration,
            };
            let x0 = v.x(c.start);
            let x1 = v.x(c.start + dur);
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
                x0 + 8.0,
                y + 18.0,
                11.5,
                paint::TEXT,
                selected,
            );
            if let Some((id, len)) = s.stretch_preview {
                if id == c.id {
                    text(
                        cr,
                        &format!("{len:.1} s"),
                        x0 + 8.0,
                        y + lh - 12.0,
                        12.0,
                        paint::PHOSPHOR,
                        true,
                    );
                }
            } else if c.grade.lut.is_some() || !c.grade.is_neutral() || c.desqueeze.is_active() {
                let mut tags = Vec::new();
                if c.grade.lut.is_some() {
                    tags.push("LUT".to_string());
                }
                if !c.grade.is_neutral() && c.grade.lut.is_none() {
                    tags.push("graded".to_string());
                }
                if c.desqueeze.factor > 1.0 {
                    tags.push(format!("{:.2}x", c.desqueeze.factor));
                }
                text(
                    cr,
                    &tags.join(" · "),
                    x0 + 8.0,
                    y + 33.0,
                    10.0,
                    paint::DIM,
                    false,
                );
            }
            cr.restore()?;
            // Stretch handle on pictures and titles.
            if (c.is_image() || c.is_title()) && t == TrackRef::Video {
                let hot = s
                    .hover
                    .map(|(hx, hy)| {
                        (hx - x1).abs() <= HANDLE && lane_at(hy) == Some(TrackRef::Video)
                    })
                    .unwrap_or(false)
                    || matches!(s.stretch_preview, Some((id, _)) if id == c.id);
                let pulse = if hot {
                    0.6 + 0.4
                        * ((Instant::now().elapsed().as_secs_f64()
                            + glib::monotonic_time() as f64 / 1e6)
                            * 6.0)
                            .sin()
                            .abs()
                } else {
                    0.35
                };
                rounded(cr, x1 - 7.0, y + lh / 2.0 - 14.0, 6.0, 28.0, 3.0);
                set(cr, paint::PHOSPHOR, pulse);
                cr.fill()?;
                if hot {
                    text(
                        cr,
                        "⟷ drag to stretch",
                        (x1 - 120.0).max(x0 + 4.0),
                        y + lh - 10.0,
                        10.5,
                        paint::PHOSPHOR,
                        true,
                    );
                    app.w().timeline.queue_draw();
                }
            }
        }
    }

    // Live narration take.
    if let Some(r) = &s.recorder {
        let (y, lh) = lane_rect(TrackRef::Narration);
        let x0 = v.x(r.start_at);
        let x1 = v.x(r.start_at + r.elapsed());
        rounded(cr, x0, y + 4.0, (x1 - x0).max(2.0), lh - 8.0, 5.0);
        set(cr, paint::RED, 0.25);
        cr.fill()?;
        let mid = y + lh / 2.0;
        set(cr, paint::RED, 0.95);
        for (i, db) in s.live_levels.iter().enumerate() {
            let x = v.x(r.start_at + i as f64 * 0.05);
            let a = crate::narration::meter_fraction(*db) * (lh / 2.0 - 6.0);
            cr.rectangle(x, mid - a, (0.05 * v.pps).max(1.0), a * 2.0);
        }
        cr.fill()?;
        text(cr, "● REC", x0 + 6.0, y + 16.0, 11.0, paint::RED, true);
    }

    // Selection.
    if let Some(sel) = s.selection {
        let x0 = v.x(sel.lo());
        let x1 = v.x(sel.hi());
        let (ya, yb) = match sel.scope {
            crate::edit::Scope::All => (RULER_H, total_height()),
            crate::edit::Scope::One(t) => {
                let (y, lh) = lane_rect(t);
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
            cr.rectangle(
                v.x(a0),
                RULER_H,
                v.x(a1) - v.x(a0),
                total_height() - RULER_H,
            );
            cr.fill()?;
        }
    }

    // Empty-project steps.
    if s.project.duration() <= 0.0 {
        let cx = LABEL_W + 40.0;
        let steps = [
            "1   Drag your videos, sound or pictures here (or press Add media)",
            "2   Drag across the timeline to pick a range, then Cut, Copy or Delete",
            "3   Right-click empty space to add a picture, title card or credits",
            "4   Press Export for a Blu-ray or Jellyfin file",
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
    for (t, lh) in lanes() {
        let (y, _) = lane_rect(t);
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
        let t = v.t(x) - c.start + c.inpoint;
        let i = (t * 100.0) as usize;
        if let Some(&pk) = peaks.get(i) {
            let a = (pk as f64).min(1.0) * height / 2.0;
            cr.rectangle(x, mid - a, 1.0, (a * 2.0).max(1.0));
        }
        x += 2.0;
    }
    cr.fill()
}
