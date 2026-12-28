// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! "Measure it from this clip": the squeezed frame with an oval to put
//! around something round. The maths is in `measure.rs`.

use super::App;
use crate::desqueeze::times;
use crate::measure::{Grab, Oval};
use crate::project::ClipKind;
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

pub fn open(app: &Rc<App>, id: u64) {
    let (path, t, w, h) = {
        let s = app.state.borrow();
        let Some((_, c)) = s.project.find(id) else {
            return;
        };
        let ClipKind::Media {
            path, src_w, src_h, ..
        } = &c.kind
        else {
            return;
        };
        // The frame under the playhead, or the first one.
        let into = (s.playhead - c.start).clamp(0.0, (c.duration - 0.1).max(0.0));
        (
            PathBuf::from(path),
            c.inpoint + into * c.speed(),
            *src_w,
            *src_h,
        )
    };
    let dlg = adw::Dialog::new();
    dlg.set_title("Measure the squeeze");
    dlg.set_content_width(1100);
    dlg.set_content_height(760);
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 10);
    for m in [
        gtk::Box::set_margin_top,
        gtk::Box::set_margin_start,
        gtk::Box::set_margin_end,
        gtk::Box::set_margin_bottom,
    ] {
        m(&bx, 14);
    }
    let tip = gtk::Label::new(Some(
        "Find a frame with something round that faces the camera: a ball, a plate, a wheel, \
         a lens cap. Drag the oval's sides close to its edge, then press Snap to edges. Bigger and nearer the \
         middle is better, at the distance you usually film.",
    ));
    tip.set_wrap(true);
    tip.set_xalign(0.0);
    let area = gtk::DrawingArea::new();
    area.set_vexpand(true);
    area.set_hexpand(true);
    let shape = gtk::AspectFrame::new(0.5, 0.5, w as f32 / h.max(1) as f32, false);
    shape.set_child(Some(&area));
    let result = gtk::Label::new(Some("Reading the frame…"));
    result.add_css_class("title-3");
    result.set_hexpand(true);
    result.set_xalign(0.0);
    let snap = gtk::Button::with_label("Snap to edges");
    let save = gtk::Button::with_label("Use and save the lens…");
    let use_b = gtk::Button::with_label("Use it");
    use_b.add_css_class("suggested-action");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&result);
    row.append(&snap);
    row.append(&save);
    row.append(&use_b);
    bx.append(&tip);
    bx.append(&shape);
    bx.append(&row);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&bx));
    dlg.set_child(Some(&view));

    let oval = Rc::new(Cell::new(Oval::default()));
    let size = Rc::new(Cell::new((w, h)));
    let picture: Rc<RefCell<Option<gtk::cairo::ImageSurface>>> = Rc::default();
    let update = {
        let (oval, size, picture) = (oval.clone(), size.clone(), picture.clone());
        let (result, save, use_b, area) =
            (result.clone(), save.clone(), use_b.clone(), area.clone());
        Rc::new(move || {
            let (w, h) = size.get();
            let f = oval
                .get()
                .factor(w, h)
                .filter(|_| picture.borrow().is_some());
            match f {
                Some(f) => result.set_text(&format!("Squeeze: {}", times(f))),
                None if picture.borrow().is_some() => {
                    result.set_text("The oval should be taller than it is wide")
                }
                None => {}
            }
            save.set_sensitive(f.is_some());
            use_b.set_sensitive(f.is_some());
            area.queue_draw();
        })
    };
    update();
    let still: Rc<RefCell<Option<Rc<crate::media::Still>>>> = Rc::default();
    {
        let (oval, still, update, result) =
            (oval.clone(), still.clone(), update.clone(), result.clone());
        snap.connect_clicked(move |_| {
            let Some(s) = still.borrow().clone() else {
                return;
            };
            match oval.get().snapped(&s) {
                Some(o) => {
                    oval.set(o);
                    update();
                }
                None => result.set_text("No clear edge there. Place it by hand."),
            }
        });
    }
    {
        let (oval, picture) = (oval.clone(), picture.clone());
        area.set_draw_func(move |_, cr, aw, ah| {
            let (aw, ah) = (aw as f64, ah as f64);
            let p = picture.borrow();
            let Some(p) = p.as_ref() else { return };
            let _ = cr.save();
            cr.scale(aw / p.width() as f64, ah / p.height() as f64);
            let _ = cr.set_source_surface(p, 0.0, 0.0);
            let _ = cr.paint();
            let _ = cr.restore();
            let o = oval.get();
            let (x, y) = (o.x0 * aw, o.y0 * ah);
            let (ow, oh) = ((o.x1 - o.x0) * aw, (o.y1 - o.y0) * ah);
            if ow < 1.0 || oh < 1.0 {
                return;
            }
            // Dark under green, so it shows on any picture.
            for (width, (r, g, b)) in [(4.0, (0.0, 0.0, 0.0)), (2.0, (0.2, 1.0, 0.54))] {
                cr.set_line_width(width);
                cr.set_source_rgb(r, g, b);
                let _ = cr.save();
                cr.translate(x + ow / 2.0, y + oh / 2.0);
                cr.scale(ow / 2.0, oh / 2.0);
                cr.new_sub_path();
                cr.arc(0.0, 0.0, 1.0, 0.0, std::f64::consts::TAU);
                let _ = cr.restore();
                let _ = cr.stroke();
                for (hx, hy) in [
                    (x, y + oh / 2.0),
                    (x + ow, y + oh / 2.0),
                    (x + ow / 2.0, y),
                    (x + ow / 2.0, y + oh),
                ] {
                    let r = 3.0 + width / 2.0;
                    cr.rectangle(hx - r, hy - r, 2.0 * r, 2.0 * r);
                    let _ = cr.fill();
                }
            }
        });
    }
    let drag = gtk::GestureDrag::new();
    let from = Rc::new(Cell::new((Oval::default(), Grab::Move, 0.0, 0.0)));
    {
        let (oval, from, area) = (oval.clone(), from.clone(), area.clone());
        drag.connect_drag_begin(move |_, x, y| {
            let (aw, ah) = (area.width().max(1) as f64, area.height().max(1) as f64);
            let (fx, fy) = (x / aw, y / ah);
            let o = oval.get();
            from.set((o, o.grab(fx, fy, 14.0 / aw, 14.0 / ah), fx, fy));
        });
    }
    {
        let (oval, update, area) = (oval.clone(), update.clone(), area.clone());
        drag.connect_drag_update(move |_, dx, dy| {
            let (aw, ah) = (area.width().max(1) as f64, area.height().max(1) as f64);
            let (o, g, x, y) = from.get();
            oval.set(o.dragged(g, x, y, dx / aw, dy / ah));
            update();
        });
    }
    area.add_controller(drag);

    for (b, then_save) in [(&use_b, false), (&save, true)] {
        let (a, d, oval, size) = (app.clone(), dlg.clone(), oval.clone(), size.clone());
        b.connect_clicked(move |_| {
            let (w, h) = size.get();
            let Some(f) = oval.get().factor(w, h) else {
                return;
            };
            let set = a.edit(move |p| {
                p.find_mut(id).map(|(_, c)| {
                    c.desqueeze.factor = f;
                    c.desqueeze.lens_name = None;
                    c.desqueeze.clone()
                })
            });
            d.close();
            if let Some(set) = set.filter(|_| then_save) {
                super::dialogs::save_lens(&a, &set);
            }
        });
    }
    glib::spawn_future_local(async move {
        let got = gio::spawn_blocking(move || crate::media::frame_at(&path, t, 2400)).await;
        match got.unwrap_or_else(|_| Err("the reader stopped".into())) {
            Ok(s) => {
                // A clip filmed upright is stored on its side.
                if (s.width > s.height) != (w > h) {
                    size.set((h, w));
                    shape.set_ratio(h as f32 / w.max(1) as f32);
                }
                *picture.borrow_mut() = super::timeline_view::thumb_surface(&s);
                *still.borrow_mut() = Some(Rc::new(s));
                update();
            }
            Err(e) => result.set_text(&format!("Can't read this frame: {e}")),
        }
    });
    dlg.present(Some(&app.w().window));
}
