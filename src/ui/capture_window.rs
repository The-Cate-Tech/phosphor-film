// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! "Record from capture card": pick the card, its mode, the sound and the
//! lens; see the picture desqueezed live; record; the take lands on the
//! timeline already desqueezed. See `capture.rs` and docs/CAPTURE.md.

use super::App;
use crate::capture::{self, Device, Settings};
use crate::desqueeze::{Coverage, Desqueeze};
use adw::prelude::*;
use gst::prelude::*;
use gtk::{gdk, glib};
use std::cell::RefCell;
use std::rc::Rc;

struct Win {
    window: adw::Window,
    picture: gtk::Picture,
    frame: gtk::AspectFrame,
    video: gtk::DropDown,
    mode: gtk::DropDown,
    audio: gtk::DropDown,
    lens: gtk::DropDown,
    area: gtk::DropDown,
    factor: gtk::SpinButton,
    bake: gtk::Switch,
    add: gtk::CheckButton,
    record: gtk::ToggleButton,
    status: gtk::Label,
    meter: gtk::LevelBar,
    devices: RefCell<(Vec<Device>, Vec<Device>)>,
    running: RefCell<Option<capture::Recorder>>,
    out_dir: RefCell<std::path::PathBuf>,
    /// Lens choices offered (index 0 = normal lens).
    lenses: RefCell<Vec<Desqueeze>>,
    building: std::cell::Cell<bool>,
}

pub fn open(app: &Rc<App>) {
    let window = adw::Window::builder()
        .title("Record from capture card")
        .default_width(1180)
        .default_height(720)
        .transient_for(&app.w().window)
        .build();
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Fill);
    picture.add_css_class("phosphor-viewer");
    let frame = gtk::AspectFrame::new(0.5, 0.5, 16.0 / 9.0, false);
    frame.set_child(Some(&picture));
    frame.set_hexpand(true);
    frame.set_vexpand(true);

    let side = gtk::Box::new(gtk::Orientation::Vertical, 10);
    side.set_width_request(360);
    side.set_margin_top(12);
    side.set_margin_bottom(12);
    side.set_margin_start(12);
    side.set_margin_end(12);
    let label = |t: &str| {
        let l = gtk::Label::new(Some(t));
        l.set_xalign(0.0);
        l.add_css_class("heading");
        l
    };
    let video = gtk::DropDown::from_strings(&[]);
    let mode = gtk::DropDown::from_strings(&[]);
    let audio = gtk::DropDown::from_strings(&[]);
    let refresh = gtk::Button::with_label("Look for devices again");
    let lens = gtk::DropDown::from_strings(&[]);
    let area = gtk::DropDown::from_strings(&["Shot full frame", "Shot Super 35 / APS-C"]);
    let factor = gtk::SpinButton::with_range(1.0, crate::desqueeze::MAX_FACTOR, 0.005);
    factor.set_digits(3);
    let bake = gtk::Switch::new();
    bake.set_valign(gtk::Align::Center);
    let add = gtk::CheckButton::with_label("Put the take on the timeline when I stop");
    add.set_active(true);
    let folder = gtk::Button::with_label("Change folder…");
    let folder_label = gtk::Label::new(None);
    folder_label.set_xalign(0.0);
    folder_label.set_wrap(true);
    folder_label.add_css_class("dim-label");
    let record = gtk::ToggleButton::with_label("Record");
    record.add_css_class("destructive-action");
    record.add_css_class("pill");
    let status = gtk::Label::new(Some("Not recording"));
    status.add_css_class("phosphor-readout");
    let meter = gtk::LevelBar::for_interval(0.0, 1.0);
    meter.add_css_class("phosphor-meter");
    let note = gtk::Label::new(Some(
        "Off: the card's original (squeezed) picture is recorded untouched, and Film \
         desqueezes it on the timeline. Best quality.\n\
         On: the recorded file is already stretched, for other apps.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("dim-label");

    side.append(&label("Capture card"));
    side.append(&video);
    side.append(&mode);
    side.append(&label("Sound"));
    side.append(&audio);
    side.append(&refresh);
    side.append(&label("Lens"));
    side.append(&lens);
    side.append(&area);
    side.append(&super::inspector_labelled("Exact factor", &factor));
    side.append(&super::inspector_labelled(
        "Bake the desqueeze into the file",
        &bake,
    ));
    side.append(&note);
    side.append(&label("Save to"));
    side.append(&folder_label);
    side.append(&folder);
    side.append(&add);
    let sp = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sp.set_vexpand(true);
    side.append(&sp);
    side.append(&meter);
    side.append(&status);
    side.append(&record);
    let scroller = gtk::ScrolledWindow::builder()
        .child(&side)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();

    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let pv = gtk::Box::new(gtk::Orientation::Vertical, 0);
    pv.set_margin_top(12);
    pv.set_margin_bottom(12);
    pv.set_margin_start(12);
    pv.set_hexpand(true);
    pv.set_size_request(560, 315);
    pv.append(&frame);
    body.append(&pv);
    body.append(&scroller);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&body));
    window.set_content(Some(&tv));

    let out_dir = capture::default_dir();
    folder_label.set_text(&out_dir.display().to_string());
    let w = Rc::new(Win {
        window: window.clone(),
        picture,
        frame,
        video,
        mode,
        audio,
        lens,
        area,
        factor,
        bake,
        add,
        record,
        status,
        meter,
        devices: RefCell::new((vec![], vec![])),
        running: RefCell::new(None),
        out_dir: RefCell::new(out_dir),
        lenses: RefCell::new(vec![]),
        building: std::cell::Cell::new(false),
    });

    fill_lenses(app, &w);
    scan(&w);

    // Any change: restart the preview with the new settings.
    let restart = {
        let a = app.clone();
        let w = w.clone();
        Rc::new(move || {
            if w.building.get() || w.record.is_active() {
                return;
            }
            start_preview(&a, &w);
        })
    };
    {
        let (w2, r) = (w.clone(), restart.clone());
        w.video.connect_selected_notify(move |_| {
            fill_modes(&w2);
            r();
        });
        let r = restart.clone();
        w.mode.connect_selected_notify(move |_| r());
        let r = restart.clone();
        w.audio.connect_selected_notify(move |_| r());
        let w2 = w.clone();
        w.lens.connect_selected_notify(move |d| {
            let l = w2
                .lenses
                .borrow()
                .get(d.selected() as usize)
                .cloned()
                .unwrap_or_default();
            w2.building.set(true);
            w2.factor.set_value(l.factor.max(1.0));
            w2.building.set(false);
            update_shape(&w2);
        });
        let w2 = w.clone();
        w.factor.connect_value_changed(move |_| update_shape(&w2));
        let w2 = w.clone();
        w.area.connect_selected_notify(move |_| update_shape(&w2));
        let r = restart.clone();
        let w2 = w.clone();
        refresh.connect_clicked(move |_| {
            stop_running(&w2);
            scan(&w2);
            r();
        });
        let w2 = w.clone();
        let win = window.clone();
        folder.connect_clicked(move |_| {
            let d = gtk::FileDialog::builder()
                .title("Save captures to")
                .modal(true)
                .build();
            let w3 = w2.clone();
            let fl = folder_label.clone();
            d.select_folder(Some(&win), gtk::gio::Cancellable::NONE, move |res| {
                if let Some(p) = res.ok().and_then(|f| f.path()) {
                    fl.set_text(&p.display().to_string());
                    *w3.out_dir.borrow_mut() = p;
                }
            });
        });
        let a = app.clone();
        let w2 = w.clone();
        w.record.connect_toggled(move |b| {
            if w2.building.get() {
                return;
            }
            if b.is_active() {
                start_recording(&a, &w2);
            } else {
                finish_recording(&a, &w2);
            }
        });
    }
    // Meter, timer, errors.
    {
        let w2 = w.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            if !w2.window.is_visible() {
                return glib::ControlFlow::Break;
            }
            let run = w2.running.borrow();
            if let Some(r) = run.as_ref() {
                let (peak, err) = r.poll();
                if let Some(p) = peak {
                    w2.meter.set_value(crate::narration::meter_fraction(p));
                }
                if let Some(e) = err {
                    w2.status.set_text(&format!("Problem: {e}"));
                } else if r.path.is_some() {
                    let t = r.elapsed() as u64;
                    w2.status.set_text(&format!(
                        "REC  {:02}:{:02}:{:02}   {:.1} GB",
                        t / 3600,
                        (t / 60) % 60,
                        t % 60,
                        r.file_size() as f64 / 1e9
                    ));
                }
            }
            glib::ControlFlow::Continue
        });
    }
    let w2 = w.clone();
    let a = app.clone();
    window.connect_close_request(move |_| {
        if w2.record.is_active() {
            finish_recording(&a, &w2);
        }
        stop_running(&w2);
        glib::Propagation::Proceed
    });
    window.present();
    restart();
}

fn fill_lenses(app: &Rc<App>, w: &Win) {
    let mut opts: Vec<Desqueeze> = vec![Desqueeze::default()];
    let mut names: Vec<String> = vec!["Normal lens (no squeeze)".into()];
    let project_lens = app.state.borrow().project.lens.clone();
    if let Some(l) = &project_lens {
        names.push(format!(
            "Project lens ({})",
            crate::desqueeze::times(l.factor)
        ));
        opts.push(l.clone());
    }
    for l in app.lenses().iter() {
        names.push(format!(
            "{} · {}",
            l.name,
            crate::desqueeze::times(l.factor)
        ));
        opts.push(l.to_desqueeze(l.coverage));
    }
    for f in crate::desqueeze::FACTORS.iter().copied() {
        names.push(format!("Any {} lens", crate::desqueeze::times(f)));
        opts.push(Desqueeze {
            factor: f,
            ..Default::default()
        });
    }
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    w.building.set(true);
    w.lens.set_model(Some(&gtk::StringList::new(&refs)));
    *w.lenses.borrow_mut() = opts;
    let start = if project_lens.is_some() { 1 } else { 0 };
    w.lens.set_selected(start);
    w.factor
        .set_value(w.lenses.borrow()[start as usize].factor.max(1.0));
    w.building.set(false);
}

fn scan(w: &Win) {
    w.building.set(true);
    let (v, a) = capture::list_devices();
    let vn: Vec<String> = if v.is_empty() {
        vec!["No capture card or camera found".into()]
    } else {
        v.iter().map(|d| d.name.clone()).collect()
    };
    let mut an: Vec<String> = vec!["No sound".into()];
    an.extend(a.iter().map(|d| d.name.clone()));
    // Pre-select a sound source that sounds like the card (same name / HDMI).
    let guess = v.first().and_then(|vd| {
        let key = vd
            .name
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_lowercase();
        a.iter().position(|ad| {
            let n = ad.name.to_lowercase();
            (!key.is_empty() && n.contains(&key)) || n.contains("hdmi") || n.contains("capture")
        })
    });
    w.video.set_model(Some(&gtk::StringList::new(
        &vn.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
    )));
    w.audio.set_model(Some(&gtk::StringList::new(
        &an.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
    )));
    w.audio
        .set_selected(guess.map(|i| i as u32 + 1).unwrap_or(0));
    *w.devices.borrow_mut() = (v, a);
    fill_modes(w);
    w.building.set(false);
}

fn fill_modes(w: &Win) {
    let devs = w.devices.borrow();
    let modes = devs
        .0
        .get(w.video.selected() as usize)
        .map(|d| d.modes.clone())
        .unwrap_or_default();
    let names: Vec<String> = modes.iter().map(|m| m.label()).collect();
    let was = w.building.replace(true);
    w.mode.set_model(Some(&gtk::StringList::new(
        &names.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
    )));
    w.mode.set_selected(0);
    w.building.set(was);
}

fn current_desqueeze(w: &Win) -> Desqueeze {
    let mut d = w
        .lenses
        .borrow()
        .get(w.lens.selected() as usize)
        .cloned()
        .unwrap_or_default();
    let f = w.factor.value();
    if (f - d.factor).abs() > 0.001 {
        d.factor = if f < crate::desqueeze::MIN_FACTOR {
            1.0
        } else {
            f
        };
        d.lens_name = None;
    }
    d.footage_area = if w.area.selected() == 1 {
        Coverage::Super35
    } else {
        Coverage::FullFrame
    };
    d
}

fn settings(w: &Win) -> Option<Settings> {
    let devs = w.devices.borrow();
    let dev = devs.0.get(w.video.selected() as usize)?;
    let mode = dev.modes.get(w.mode.selected() as usize)?.clone();
    Some(Settings {
        mode,
        desqueeze: current_desqueeze(w),
        bake: w.bake.is_active(),
        out_dir: w.out_dir.borrow().clone(),
    })
}

/// Desqueezed live preview: the GPU stretches the picture to the lens shape.
fn update_shape(w: &Win) {
    if let Some(s) = settings(w) {
        w.frame.set_ratio(s.preview_aspect() as f32);
    }
}

fn sources(w: &Win) -> Option<(gst::Element, Option<gst::Element>)> {
    let devs = w.devices.borrow();
    let v = gst::prelude::DeviceExt::create_element(
        &devs.0.get(w.video.selected() as usize)?.device,
        None,
    )
    .ok()?;
    let a = match w.audio.selected() {
        0 => None,
        i => devs
            .1
            .get(i as usize - 1)
            .and_then(|d| gst::prelude::DeviceExt::create_element(&d.device, None).ok()),
    };
    Some((v, a))
}

fn preview_sink(w: &Win) -> gst::Element {
    match gst::ElementFactory::make("gtk4paintablesink").build() {
        Ok(sink) => {
            let paintable = sink.property::<gdk::Paintable>("paintable");
            w.picture.set_paintable(Some(&paintable));
            let gl = paintable
                .property::<Option<gdk::GLContext>>("gl-context")
                .is_some();
            if gl {
                gst::ElementFactory::make("glsinkbin")
                    .property("sink", &sink)
                    .build()
                    .unwrap_or(sink)
            } else {
                sink
            }
        }
        Err(_) => gst::ElementFactory::make("fakesink")
            .build()
            .expect("fakesink"),
    }
}

fn stop_running(w: &Win) {
    if let Some(r) = w.running.borrow_mut().take() {
        let _ = r.pipeline.set_state(gst::State::Null);
    }
}

fn start_preview(app: &Rc<App>, w: &Rc<Win>) {
    stop_running(w);
    update_shape(w);
    let Some(s) = settings(w) else {
        w.status
            .set_text("Connect a capture card, then press Look for devices again");
        return;
    };
    let Some((v, a)) = sources(w) else { return };
    match capture::start(&s, v, a, preview_sink(w), false) {
        Ok(r) => {
            *w.running.borrow_mut() = Some(r);
            w.status.set_text("Previewing (not recording)");
        }
        Err(e) => {
            w.status.set_text(&e);
            app.toast(&e);
        }
    }
}

fn start_recording(app: &Rc<App>, w: &Rc<Win>) {
    stop_running(w);
    let (Some(s), Some((v, a))) = (settings(w), sources(w)) else {
        app.toast("No capture card selected");
        w.building.set(true);
        w.record.set_active(false);
        w.building.set(false);
        return;
    };
    match capture::start(&s, v, a, preview_sink(w), true) {
        Ok(r) => {
            *w.running.borrow_mut() = Some(r);
            w.record.set_label("■ Stop");
            for wd in [
                w.video.upcast_ref::<gtk::Widget>(),
                w.mode.upcast_ref(),
                w.audio.upcast_ref(),
                w.bake.upcast_ref(),
            ] {
                wd.set_sensitive(false);
            }
        }
        Err(e) => {
            app.toast(&format!("Can't record: {e}"));
            w.building.set(true);
            w.record.set_active(false);
            w.building.set(false);
            start_preview(app, w);
        }
    }
}

fn finish_recording(app: &Rc<App>, w: &Rc<Win>) {
    let r = w.running.borrow_mut().take();
    w.record.set_label("Record");
    for wd in [
        w.video.upcast_ref::<gtk::Widget>(),
        w.mode.upcast_ref(),
        w.audio.upcast_ref(),
        w.bake.upcast_ref(),
    ] {
        wd.set_sensitive(true);
    }
    w.meter.set_value(0.0);
    let Some(r) = r else { return };
    match r.stop() {
        Ok(Some((path, secs))) => {
            w.status
                .set_text(&format!("Saved {:.0} s to {}", secs, path.display()));
            app.toast(&format!("Capture saved: {}", path.display()));
            if w.add.is_active() {
                let at = app.state.borrow().project.video.end();
                app.import(vec![path], crate::project::TrackRef::Video, at);
            }
        }
        Ok(None) => {}
        Err(e) => app.toast(&format!("The capture may be incomplete: {e}")),
    }
    start_preview(app, w);
}
