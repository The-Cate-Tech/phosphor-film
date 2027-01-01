// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The right-hand panel: settings for the selected clip.
//!
//!   Video / picture   Speed, Look (LUT, white balance, sliders, styles),
//!                     Frame and movement, Green screen and background,
//!                     Effects, Anamorphic (desqueeze)
//!   Sound             Volume, fades, voice removal, sync to camera sound
//!   Title / credits   Words, font, size, colours, animation
//!
//! Rebuilt whenever the selection changes; sliders edit live.

use super::App;
use crate::desqueeze::{self, Coverage, Direction};
use crate::fx::{Background, Behind, ClipFx, Motion, TransitionKind};
use crate::grade::{GradeParams, Style};
use crate::project::{ClipKind, TrackRef};
use crate::titles::{Animation, HAlign, TitleKind, TitleSpec, VAlign};
use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;

fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

fn heading(text: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class("title-4");
    l.set_xalign(0.0);
    l.set_margin_top(6);
    l
}

fn note(text: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class("dim-label");
    l.set_wrap(true);
    l.set_xalign(0.0);
    l
}

/// A labelled slider. `f` gets the new value.
fn slider(
    label: &str,
    lo: f64,
    hi: f64,
    step: f64,
    value: f64,
    f: impl Fn(f64) + 'static,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let l = gtk::Label::new(Some(label));
    l.set_xalign(0.0);
    let s = gtk::Scale::with_range(gtk::Orientation::Horizontal, lo, hi, step);
    s.set_value(value);
    s.set_draw_value(true);
    s.set_value_pos(gtk::PositionType::Right);
    s.set_hexpand(true);
    if lo < 0.0 && hi > 0.0 {
        s.add_mark(0.0, gtk::PositionType::Bottom, None);
    }
    s.connect_value_changed(move |s| f(s.value()));
    row.append(&l);
    row.append(&s);
    row
}

fn dropdown(items: &[&str], selected: usize, f: impl Fn(usize) + 'static) -> gtk::DropDown {
    let d = gtk::DropDown::from_strings(items);
    d.set_selected(selected as u32);
    d.connect_selected_notify(move |d| f(d.selected() as usize));
    d
}

pub fn labelled(label: &str, w: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let l = gtk::Label::new(Some(label));
    l.set_xalign(0.0);
    l.set_hexpand(true);
    b.append(&l);
    b.append(w);
    b
}

/// A group of settings that folds, and stays the way it was left.
fn group(app: &Rc<App>, panel: &gtk::Box, key: &'static str, title: &str) -> gtk::Box {
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 10);
    bx.set_margin_top(8);
    bx.set_margin_bottom(6);
    let l = gtk::Label::new(Some(title));
    l.add_css_class("heading");
    let e = gtk::Expander::new(None);
    e.set_label_widget(Some(&l));
    e.set_child(Some(&bx));
    e.set_expanded(app.open_groups.borrow().contains(key));
    let a = app.clone();
    e.connect_expanded_notify(move |e| {
        let mut g = a.open_groups.borrow_mut();
        if e.is_expanded() {
            g.insert(key.into());
        } else {
            g.remove(key);
        }
    });
    panel.append(&e);
    bx
}

/// A slider on one number of a clip's effects.
#[allow(clippy::too_many_arguments)]
fn fx_slider(
    app: &Rc<App>,
    id: u64,
    label: &str,
    lo: f64,
    hi: f64,
    step: f64,
    v: f64,
    set: fn(&mut ClipFx, f64),
) -> gtk::Box {
    let a = app.clone();
    let key = format!("fx{id}{label}");
    slider(label, lo, hi, step, v, move |v| {
        a.edit_live(&key, true, move |p| {
            if let Some((_, c)) = p.find_mut(id) {
                set(&mut c.fx, v);
            }
        });
    })
}

fn switch(on: bool, f: impl Fn(bool) + 'static) -> gtk::Switch {
    let s = gtk::Switch::new();
    s.set_active(on);
    s.set_valign(gtk::Align::Center);
    s.connect_active_notify(move |s| f(s.is_active()));
    s
}

fn edit_clip(app: &Rc<App>, id: u64, f: impl FnOnce(&mut crate::project::Clip)) {
    app.edit(|p| {
        if let Some((_, c)) = p.find_mut(id) {
            f(c);
        }
    });
}

fn speed_section(app: &Rc<App>, panel: &gtk::Box, id: u64, speed: f64) {
    let bx = group(app, panel, "speed", "Speed");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    row.add_css_class("linked");
    for s in [0.25, 0.5, 1.0, 2.0, 4.0] {
        let b = gtk::ToggleButton::with_label(&format!("{:.0}%", s * 100.0));
        b.set_active((s - speed).abs() < 1e-6);
        b.set_hexpand(true);
        let a = app.clone();
        b.connect_clicked(move |_| {
            if let Err(e) = a.edit(|p| crate::edit::set_speed(p, id, s)) {
                a.toast(&e);
            }
        });
        row.append(&b);
    }
    bx.append(&row);
    let spin = gtk::SpinButton::with_range(
        crate::fx::MIN_SPEED * 100.0,
        crate::fx::MAX_SPEED * 100.0,
        5.0,
    );
    spin.set_value(speed * 100.0);
    let a = app.clone();
    spin.connect_value_changed(move |s| {
        let v = s.value() / 100.0;
        a.edit_live(&format!("speed{id}"), true, move |p| {
            let _ = crate::edit::set_speed(p, id, v);
        });
    });
    bx.append(&labelled("Exactly (percent)", &spin));
    bx.append(&note(
        "Sound follows along at its normal pitch. To change part of a clip, drag across it on the timeline and right-click.",
    ));
}

fn frame_section(
    app: &Rc<App>,
    panel: &gtk::Box,
    id: u64,
    fx: &ClipFx,
    overlay: bool,
    dur: f64,
    is_title: bool,
) {
    let bx = group(app, panel, "frame", "Frame, fades and movement");
    let most = (dur / 2.0).clamp(0.2, 10.0);
    bx.append(&fx_slider(
        app,
        id,
        "Fade in (seconds)",
        0.0,
        most,
        0.1,
        fx.fade_in,
        |f, v| f.fade_in = v,
    ));
    bx.append(&fx_slider(
        app,
        id,
        "Fade out (seconds)",
        0.0,
        most,
        0.1,
        fx.fade_out,
        |f, v| f.fade_out = v,
    ));
    bx.append(&fx_slider(
        app,
        id,
        "Zoom",
        0.1,
        4.0,
        0.01,
        fx.zoom,
        |f, v| f.zoom = v,
    ));
    bx.append(&fx_slider(
        app,
        id,
        "Left ← → right",
        -1.0,
        1.0,
        0.01,
        fx.pos[0],
        |f, v| f.pos[0] = v,
    ));
    bx.append(&fx_slider(
        app,
        id,
        "Up ← → down",
        -1.0,
        1.0,
        0.01,
        fx.pos[1],
        |f, v| f.pos[1] = v,
    ));
    if overlay {
        // Corners in one click for picture-in-picture.
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        for (name, x, y) in [
            ("↖", -1.0, -1.0),
            ("↗", 1.0, -1.0),
            ("↙", -1.0, 1.0),
            ("↘", 1.0, 1.0),
            ("Middle", 0.0, 0.0),
        ] {
            let b = gtk::Button::with_label(name);
            b.set_hexpand(true);
            let a = app.clone();
            b.connect_clicked(move |_| {
                edit_clip(&a, id, |c| {
                    let gap = (1.0 - c.fx.zoom).max(0.0) / 2.0 - 0.02;
                    c.fx.pos = [x * gap.max(0.0), y * gap.max(0.0)];
                })
            });
            row.append(&b);
        }
        bx.append(&row);
    }
    let labels: Vec<&str> = Motion::ALL.iter().map(|m| m.label()).collect();
    let cur = Motion::ALL
        .iter()
        .position(|m| *m == fx.motion)
        .unwrap_or(0);
    let a = app.clone();
    bx.append(&labelled(
        "Movement",
        &dropdown(&labels, cur, move |i| {
            edit_clip(&a, id, |c| c.fx.motion = Motion::ALL[i])
        }),
    ));
    bx.append(&fx_slider(
        app,
        id,
        "See-through",
        0.0,
        1.0,
        0.01,
        1.0 - fx.opacity,
        |f, v| f.opacity = 1.0 - v,
    ));
    if is_title {
        return;
    }
    let a = app.clone();
    bx.append(&labelled(
        "Fit",
        &dropdown(
            &["Usual", "Fill the frame", "Show all of it"],
            match fx.fill {
                None => 0,
                Some(true) => 1,
                Some(false) => 2,
            },
            move |i| edit_clip(&a, id, |c| c.fx.fill = [None, Some(true), Some(false)][i]),
        ),
    ));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let turn = gtk::Button::with_label("Turn ↻");
    turn.set_tooltip_text(Some("Turn a quarter clockwise"));
    let a = app.clone();
    turn.connect_clicked(move |_| edit_clip(&a, id, |c| c.fx.rotate = (c.fx.rotate + 90) % 360));
    let fh = gtk::ToggleButton::with_label("Mirror");
    fh.set_active(fx.flip_h);
    let a = app.clone();
    fh.connect_clicked(move |b| {
        let v = b.is_active();
        edit_clip(&a, id, |c| c.fx.flip_h = v)
    });
    let fv = gtk::ToggleButton::with_label("Upside down");
    fv.set_active(fx.flip_v);
    let a = app.clone();
    fv.connect_clicked(move |b| {
        let v = b.is_active();
        edit_clip(&a, id, |c| c.fx.flip_v = v)
    });
    for b in [
        turn.upcast_ref::<gtk::Widget>(),
        fh.upcast_ref(),
        fv.upcast_ref(),
    ] {
        b.set_hexpand(true);
        row.append(b);
    }
    bx.append(&row);
    const CROPS: [(&str, fn(&mut ClipFx, f64)); 4] = [
        ("Crop left (%)", |f, v| f.crop[0] = v / 100.0),
        ("Crop top (%)", |f, v| f.crop[1] = v / 100.0),
        ("Crop right (%)", |f, v| f.crop[2] = v / 100.0),
        ("Crop bottom (%)", |f, v| f.crop[3] = v / 100.0),
    ];
    for (i, (name, set)) in CROPS.into_iter().enumerate() {
        bx.append(&fx_slider(
            app,
            id,
            name,
            0.0,
            45.0,
            0.5,
            fx.crop[i] * 100.0,
            set,
        ));
    }
    let b = gtk::Button::with_label("Put the frame back to normal");
    let a = app.clone();
    b.connect_clicked(move |_| {
        edit_clip(&a, id, |c| {
            c.fx = ClipFx {
                speed: c.fx.speed,
                transition: c.fx.transition,
                sound_fade_in: c.fx.sound_fade_in,
                sound_fade_out: c.fx.sound_fade_out,
                remove_voice: c.fx.remove_voice,
                spatial: c.fx.spatial,
                background: c.fx.background.clone(),
                ..Default::default()
            }
        })
    });
    bx.append(&b);
}

fn screen_section(app: &Rc<App>, panel: &gtk::Box, id: u64, clip: &crate::project::Clip) {
    let bx = group(app, panel, "screen", "Green screen and background");
    match &clip.grade.key {
        None => {
            let b = gtk::Button::with_label("Take out the green screen");
            b.add_css_class("suggested-action");
            b.set_tooltip_text(Some("Finds the green or blue on its own"));
            let a = app.clone();
            b.connect_clicked(move |b| {
                b.set_sensitive(false);
                green_screen(&a, id);
            });
            bx.append(&b);
        }
        Some(k) => {
            let k = *k;
            let set = |f: fn(&mut crate::grade::ChromaKey, f64), name: &str, v: f32| {
                let a = app.clone();
                let key = format!("key{id}{name}");
                slider(name, 0.0, 100.0, 1.0, v as f64, move |v| {
                    a.edit_live(&key, true, move |p| {
                        if let Some(k) = p.find_mut(id).and_then(|(_, c)| c.grade.key.as_mut()) {
                            f(k, v);
                        }
                    });
                })
            };
            bx.append(&set(
                |k, v| k.strength = v as f32,
                "How much to take out",
                k.strength,
            ));
            bx.append(&set(
                |k, v| k.softness = v as f32,
                "Soft edges (hair)",
                k.softness,
            ));
            bx.append(&set(
                |k, v| k.spill = v as f32,
                "Clean green off the person",
                k.spill,
            ));
            let c = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::new()));
            c.set_rgba(&gtk::gdk::RGBA::new(
                ((k.color >> 16) & 255) as f32 / 255.0,
                ((k.color >> 8) & 255) as f32 / 255.0,
                (k.color & 255) as f32 / 255.0,
                1.0,
            ));
            let a = app.clone();
            c.connect_rgba_notify(move |b| {
                let c = b.rgba();
                let v = ((c.red() * 255.0) as u32) << 16
                    | ((c.green() * 255.0) as u32) << 8
                    | (c.blue() * 255.0) as u32;
                edit_clip(&a, id, |c| {
                    if let Some(k) = &mut c.grade.key {
                        k.color = v;
                    }
                });
            });
            bx.append(&labelled("Screen colour", &c));
            let b = gtk::Button::with_label("Put the green screen back");
            let a = app.clone();
            b.connect_clicked(move |_| edit_clip(&a, id, |c| c.grade.key = None));
            bx.append(&b);
        }
    }
    // What shows behind.
    let choices = super::tools::backgrounds(app);
    let mut items: Vec<String> = vec!["Nothing".into(), "A blurred copy of this clip".into()];
    items.extend(choices.iter().map(|c| crate::library::nice_name(c)));
    items.push("Choose a file…".into());
    let cur = match clip.fx.background.as_ref().map(|b| &b.what) {
        None => 0,
        Some(Behind::Itself) => 1,
        Some(Behind::Picture { path, .. } | Behind::Video { path, .. }) => choices
            .iter()
            .position(|c| c.to_string_lossy() == path.as_str())
            .map(|i| i + 2)
            .unwrap_or_else(|| {
                items.insert(
                    2 + choices.len(),
                    crate::library::nice_name(std::path::Path::new(path)),
                );
                2 + choices.len()
            }),
    };
    let n = items.len();
    let a = app.clone();
    let refs: Vec<&str> = items.iter().map(|s| s.as_str()).collect();
    bx.append(&labelled(
        "Behind it",
        &dropdown(&refs, cur, move |i| match i {
            0 => edit_clip(&a, id, |c| c.fx.background = None),
            1 => edit_clip(&a, id, |c| {
                c.fx.background = Some(Background {
                    what: Behind::Itself,
                    blur: 60.0,
                });
                if c.grade.key.is_none() {
                    c.fx.fill = Some(false);
                }
            }),
            i if i + 1 == n => super::dialogs::pick_background(&a, id),
            i if i - 2 < choices.len() => set_background(&a, id, choices[i - 2].clone()),
            _ => {}
        }),
    ));
    if let Some(b) = &clip.fx.background {
        let a = app.clone();
        bx.append(&slider(
            "Blur the background",
            0.0,
            100.0,
            1.0,
            b.blur as f64,
            move |v| {
                a.edit_live(&format!("bgblur{id}"), true, move |p| {
                    if let Some(b) = p.find_mut(id).and_then(|(_, c)| c.fx.background.as_mut()) {
                        b.blur = v as f32;
                    }
                });
            },
        ));
    }
    let f = gtk::Button::with_label("My backgrounds folder…");
    f.set_tooltip_text(Some(
        "Pictures and videos in this folder show up in the list above",
    ));
    let a = app.clone();
    f.connect_clicked(move |_| {
        super::dialogs::pick_folder(&a, super::dialogs::Folder::Backgrounds)
    });
    bx.append(&f);
}

/// Look for the screen's colour off the GUI thread, then switch it on.
pub fn green_screen(app: &Rc<App>, id: u64) {
    let Some(c) = app.state.borrow().project.find(id).map(|(_, c)| c.clone()) else {
        return;
    };
    let app = app.clone();
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(move || crate::commands::find_screen(&c)).await;
        match r {
            Ok(Ok(k)) => {
                edit_clip(&app, id, |c| c.grade.key = Some(k));
                app.open_groups.borrow_mut().insert("screen".into());
                rebuild(&app);
                app.toast("The screen is out. Pick what goes behind on the right.");
            }
            Ok(Err(e)) => {
                app.toast(&e);
                rebuild(&app);
            }
            Err(_) => rebuild(&app),
        }
    });
}

/// Measure a background file, then put it behind the clip.
pub fn set_background(app: &Rc<App>, id: u64, path: std::path::PathBuf) {
    let app = app.clone();
    glib::spawn_future_local(async move {
        let p = path.clone();
        let info = gio::spawn_blocking(move || crate::media::probe(&p)).await;
        let what = match info {
            Ok(Ok(i)) => match i.video {
                Some(v) if i.is_image => Behind::Picture {
                    path: path.display().to_string(),
                    w: v.width,
                    h: v.height,
                },
                Some(v) if i.duration > 0.0 => Behind::Video {
                    path: path.display().to_string(),
                    w: v.width,
                    h: v.height,
                    length: i.duration,
                },
                _ => {
                    app.toast("That file has no picture in it");
                    return;
                }
            },
            Ok(Err(e)) => {
                app.toast(&e);
                return;
            }
            Err(_) => return,
        };
        edit_clip(&app, id, |c| {
            let blur = c.fx.background.as_ref().map(|b| b.blur).unwrap_or(0.0);
            c.fx.background = Some(Background { what, blur });
        });
    });
}

fn effects_section(app: &Rc<App>, panel: &gtk::Box, id: u64, fx: &ClipFx) {
    let bx = group(app, panel, "effects", "Effects");
    let s = &fx.spatial;
    bx.append(&fx_slider(
        app,
        id,
        "VHS tape",
        0.0,
        100.0,
        1.0,
        s.vhs as f64,
        |f, v| f.spatial.vhs = v as f32,
    ));
    bx.append(&fx_slider(
        app,
        id,
        "Film grain",
        0.0,
        100.0,
        1.0,
        s.grain as f64,
        |f, v| f.spatial.grain = v as f32,
    ));
    bx.append(&fx_slider(
        app,
        id,
        "Dark corners",
        0.0,
        100.0,
        1.0,
        s.vignette as f64,
        |f, v| f.spatial.vignette = v as f32,
    ));
    bx.append(&fx_slider(
        app,
        id,
        "Blur",
        0.0,
        100.0,
        1.0,
        s.blur as f64,
        |f, v| f.spatial.blur = v as f32,
    ));
    let a = app.clone();
    bx.append(&labelled(
        "White flash at the start",
        &switch(s.flash, move |v| {
            edit_clip(&a, id, |c| c.fx.spatial.flash = v)
        }),
    ));
}

fn transition_section(app: &Rc<App>, panel: &gtk::Box, id: u64) {
    let (first, over, kind) = {
        let s = app.state.borrow();
        let v = &s.project.video.clips;
        let i = v.iter().position(|c| c.id == id).unwrap_or(0);
        (
            i == 0,
            if i > 0 {
                v[i - 1].end() - v[i].start
            } else {
                0.0
            },
            v.get(i).and_then(|c| c.fx.transition),
        )
    };
    if first {
        return;
    }
    let bx = group(app, panel, "transition", "How it comes in");
    let mut items = vec!["Straight cut"];
    items.extend(TransitionKind::ALL.iter().map(|k| k.label()));
    let cur = kind
        .and_then(|k| TransitionKind::ALL.iter().position(|x| *x == k))
        .map(|i| i + 1)
        .unwrap_or(0);
    let a = app.clone();
    bx.append(&labelled(
        "Transition",
        &dropdown(&items, cur, move |i| {
            let k = if i == 0 {
                None
            } else {
                Some(TransitionKind::ALL[i - 1])
            };
            super::tools::put_transition(&a, id, k, if over > 0.05 { over } else { 1.0 });
        }),
    ));
    if kind.is_some() {
        let spin = gtk::SpinButton::with_range(0.1, 5.0, 0.1);
        spin.set_digits(1);
        spin.set_value(over);
        let a = app.clone();
        spin.connect_value_changed(move |s| {
            let v = s.value();
            a.edit_live(&format!("trans{id}"), true, move |p| {
                let _ = crate::edit::set_transition(p, id, kind, v);
            });
        });
        bx.append(&labelled("Seconds", &spin));
    }
}

pub fn rebuild(app: &Rc<App>) {
    let Some(w) = app.w.get() else { return };
    let panel = w.inspector.clone();
    clear(&panel);
    let sel = app.state.borrow().selected_clip;
    let found = sel.and_then(|id| {
        app.state
            .borrow()
            .project
            .find(id)
            .map(|(t, c)| (t, c.clone()))
    });
    let Some((track, clip)) = found else {
        panel.append(&heading("Nothing selected"));
        panel.append(&note(
            "Click a clip on the timeline to change how it looks or sounds.\n\n\
             Drag across the timeline to pick a range to cut, copy or delete.\n\n\
             Right-click empty space to add a picture, a title card or credits.",
        ));
        return;
    };
    let id = clip.id;
    panel.append(&heading(&clip.name()));
    let mut info = format!(
        "{} · starts {:.2} s · {:.2} s long",
        track.label(),
        clip.start,
        clip.duration
    );
    if let ClipKind::Media { src_w, src_h, .. } | ClipKind::Image { src_w, src_h, .. } = &clip.kind
    {
        if *src_w > 0 {
            info.push_str(&format!(" · {src_w}×{src_h}"));
        }
    }
    panel.append(&note(&info));

    // Once the screen is out, what goes behind it is the next question.
    let keyed = clip.grade.key.is_some();
    if keyed {
        screen_section(app, &panel, id, &clip);
    }
    match &clip.kind {
        ClipKind::Title(spec) => {
            title_section(app, &panel, id, spec, clip.duration);
            frame_section(app, &panel, id, &clip.fx, false, clip.duration, true);
            if track == TrackRef::Video {
                transition_section(app, &panel, id);
            }
        }
        ClipKind::Media {
            has_video: true,
            has_audio,
            src_w,
            src_h,
            ..
        } => {
            anamorphic_section(app, &panel, id, &clip.desqueeze, *src_w, *src_h);
            speed_section(app, &panel, id, clip.speed());
            if track == TrackRef::Video {
                transition_section(app, &panel, id);
            }
            look_section(app, &panel, id, &clip.grade);
            frame_section(
                app,
                &panel,
                id,
                &clip.fx,
                track != TrackRef::Video,
                clip.duration,
                false,
            );
            if !keyed {
                screen_section(app, &panel, id, &clip);
            }
            effects_section(app, &panel, id, &clip.fx);
            if *has_audio {
                sound_section(app, &panel, &clip, false);
            }
        }
        ClipKind::Image { src_w, src_h, .. } => {
            panel.append(&slider(
                "How long it shows (seconds)",
                0.5,
                60.0,
                0.5,
                clip.duration,
                {
                    let a = app.clone();
                    move |v| {
                        a.edit_live(&format!("dur{id}"), true, move |p| {
                            let _ = crate::edit::set_duration(p, id, v);
                        });
                    }
                },
            ));
            panel.append(&note(
                "Tip: you can also drag either end of the picture on the timeline.",
            ));
            if track == TrackRef::Video {
                transition_section(app, &panel, id);
            }
            look_section(app, &panel, id, &clip.grade);
            frame_section(
                app,
                &panel,
                id,
                &clip.fx,
                track != TrackRef::Video,
                clip.duration,
                false,
            );
            if !keyed {
                screen_section(app, &panel, id, &clip);
            }
            effects_section(app, &panel, id, &clip.fx);
            anamorphic_section(app, &panel, id, &clip.desqueeze, *src_w, *src_h);
        }
        ClipKind::Media { .. } => {
            speed_section(app, &panel, id, clip.speed());
            sound_section(app, &panel, &clip, true);
        }
    }
}

fn look_section(app: &Rc<App>, panel: &gtk::Box, id: u64, g: &GradeParams) {
    let panel = &group(app, panel, "look", "Look");
    use crate::camera::Camera;
    let cams: Vec<&str> = Camera::ALL.iter().map(|c| c.label()).collect();
    let cur = Camera::ALL.iter().position(|c| *c == g.camera).unwrap_or(0);
    let a = app.clone();
    let dd = dropdown(&cams, cur, move |i| {
        let cam = Camera::ALL[i];
        edit_clip(&a, id, |c| c.grade.camera = cam);
        // The whole shoot is usually filmed the same way.
        let others = {
            let s = a.state.borrow();
            s.project
                .all_clips()
                .filter(|(_, c)| c.id != id && c.has_picture() && c.grade.camera != cam)
                .count()
        };
        if others > 0 {
            let a2 = a.clone();
            let s = if others == 1 { "" } else { "s" };
            a.toast_action(
                &format!("Also use {} for the other {others} clip{s}?", cam.label()),
                "Use for all",
                move || {
                    a2.edit(|p| {
                        p.each_clip_mut(|c| {
                            if c.has_picture() {
                                c.grade.camera = cam;
                            }
                        })
                    });
                },
            );
        }
    });
    dd.set_tooltip_text(Some(
        "Flat, grey-looking footage was filmed in a log mode. Pick it here and Film turns it into normal colours.",
    ));
    panel.append(&labelled("Filmed in", &dd));
    if g.camera != Camera::Normal {
        panel.append(&note(
            "A neutral conversion to normal colours. For the maker's own look, choose Normal colours here and load their LUT below.",
        ));
    }
    let labels: Vec<&str> = Style::ALL.iter().map(|s| s.label()).collect();
    let cur = Style::ALL.iter().position(|s| *s == g.style).unwrap_or(0);
    let a = app.clone();
    panel.append(&labelled(
        "Style",
        &dropdown(&labels, cur, move |i| {
            edit_clip(&a, id, |c| c.grade.style = Style::ALL[i])
        }),
    ));
    // LUT row.
    let lut_name = g
        .lut
        .as_ref()
        .and_then(|p| {
            std::path::Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "No LUT".into());
    let lut_btn = gtk::Button::with_label(&lut_name);
    lut_btn.set_tooltip_text(Some(
        "Choose a .cube or .lut file, e.g. Panasonic's V-Log to V-709",
    ));
    let a = app.clone();
    lut_btn.connect_clicked(move |_| super::dialogs::pick_lut(&a, id));
    let clear_b = gtk::Button::from_icon_name("pf-clear-symbolic");
    clear_b.set_tooltip_text(Some("Remove the LUT"));
    clear_b.set_sensitive(g.lut.is_some());
    let a = app.clone();
    clear_b.connect_clicked(move |_| {
        a.edit(|p| {
            if let Some((_, c)) = p.find_mut(id) {
                c.grade.lut = None;
            }
        });
    });
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    lut_btn.set_hexpand(true);
    row.append(&lut_btn);
    row.append(&clear_b);
    panel.append(&labelled("LUT", &row));
    let grade_slider =
        |label: &str, lo: f64, hi: f64, step: f64, v: f64, set: fn(&mut GradeParams, f32)| {
            let a = app.clone();
            let key = format!("grade{id}{label}");
            slider(label, lo, hi, step, v, move |v| {
                a.edit_live(&key, true, move |p| {
                    if let Some((_, c)) = p.find_mut(id) {
                        set(&mut c.grade, v as f32);
                        c.grade = c.grade.clone().clamped();
                    }
                });
            })
        };
    if g.lut.is_some() {
        panel.append(&grade_slider(
            "LUT strength",
            0.0,
            1.0,
            0.05,
            g.lut_strength as f64,
            |g, v| g.lut_strength = v,
        ));
    }
    panel.append(&grade_slider(
        "Temperature (cool ← → warm)",
        -100.0,
        100.0,
        1.0,
        g.temperature as f64,
        |g, v| g.temperature = v,
    ));
    panel.append(&grade_slider(
        "Tint (green ← → magenta)",
        -100.0,
        100.0,
        1.0,
        g.tint as f64,
        |g, v| g.tint = v,
    ));
    panel.append(&grade_slider(
        "Brightness (stops)",
        -3.0,
        3.0,
        0.05,
        g.brightness as f64,
        |g, v| g.brightness = v,
    ));
    panel.append(&grade_slider(
        "Shadows",
        -100.0,
        100.0,
        1.0,
        g.shadows as f64,
        |g, v| g.shadows = v,
    ));
    panel.append(&grade_slider(
        "Highlights",
        -100.0,
        100.0,
        1.0,
        g.highlights as f64,
        |g, v| g.highlights = v,
    ));
    panel.append(&grade_slider(
        "Contrast",
        -100.0,
        100.0,
        1.0,
        g.contrast as f64,
        |g, v| g.contrast = v,
    ));
    panel.append(&grade_slider(
        "Colour strength",
        -100.0,
        100.0,
        1.0,
        g.saturation as f64,
        |g, v| g.saturation = v,
    ));
    if g.style != Style::None {
        panel.append(&grade_slider(
            "Style strength",
            0.0,
            1.0,
            0.05,
            g.style_amount as f64,
            |g, v| g.style_amount = v,
        ));
    }
    let btns = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let reset = gtk::Button::with_label("Reset look");
    let a = app.clone();
    reset.connect_clicked(move |_| {
        a.edit(|p| {
            if let Some((_, c)) = p.find_mut(id) {
                // The green screen isn't part of the look.
                c.grade = GradeParams {
                    key: c.grade.key,
                    ..Default::default()
                };
            }
        });
    });
    let all = gtk::Button::with_label("Use on every clip");
    all.set_tooltip_text(Some(
        "Copy this look (LUT included) to every video clip and picture",
    ));
    let a = app.clone();
    all.connect_clicked(move |_| {
        a.edit(|p| {
            let g = p.find(id).map(|(_, c)| c.grade.clone());
            if let Some(g) = g {
                for c in p.video.clips.iter_mut() {
                    if !c.is_title() {
                        c.grade = GradeParams {
                            key: c.grade.key,
                            ..g.clone()
                        };
                    }
                }
            }
        });
    });
    btns.append(&reset);
    btns.append(&all);
    panel.append(&btns);
}

fn anamorphic_section(
    app: &Rc<App>,
    panel: &gtk::Box,
    id: u64,
    d: &desqueeze::Desqueeze,
    src_w: u32,
    src_h: u32,
) {
    let set = {
        let a = app.clone();
        move |f: Box<dyn Fn(&mut desqueeze::Desqueeze)>| {
            a.edit(move |p| {
                if let Some((_, c)) = p.find_mut(id) {
                    f(&mut c.desqueeze);
                }
            });
        }
    };
    let set = Rc::new(set);
    // One menu does it all: squeeze, what the lens covers, corner trim.
    let mut menu: Vec<(String, Option<desqueeze::Choice>)> =
        desqueeze::choices(&app.state.borrow().settings.lenses)
            .into_iter()
            .map(|c| (c.label(), Some(c)))
            .collect();
    let all: Vec<_> = menu.iter().flat_map(|m| m.1.clone()).collect();
    let mut sel = desqueeze::chosen(&all, d).unwrap_or_else(|| {
        // A factor of its own, or a lens no longer on the list.
        let name = d.lens_name.clone().unwrap_or("Your own".into());
        let label = format!("{name} · {}", desqueeze::times(d.factor));
        menu.insert(1, (label, Some(desqueeze::Choice::Factor(d.factor))));
        1
    });
    let is_film = matches!(
        app.state.borrow().project.find(id),
        Some((_, c)) if matches!(c.kind, ClipKind::Media { .. })
    );
    if src_w > 0 && is_film {
        menu.insert(1, ("Measure it from this clip…".into(), None));
        sel += (sel > 0) as usize;
    }
    let refs: Vec<&str> = menu.iter().map(|m| m.0.as_str()).collect();
    let s2 = set.clone();
    let a = app.clone();
    let what: Vec<_> = menu.iter().map(|m| m.1.clone()).collect();
    let dd = dropdown(&refs, sel, move |i| match what.get(i).cloned() {
        Some(Some(c)) => s2(Box::new(move |d| c.apply(d))),
        Some(None) => {
            super::measure_window::open(&a, id);
            // Back to what the clip has, in case nothing gets measured.
            rebuild(&a);
        }
        None => {}
    });
    let head = gtk::Label::new(Some("Scale for this lens"));
    head.set_xalign(0.0);
    head.add_css_class("heading");
    panel.append(&head);
    panel.append(&dd);
    // The menu is always in sight; the rest folds away.
    let panel = &group(app, panel, "anamorphic", "Lens details");
    // Any factor, for odd lenses.
    let spin = gtk::SpinButton::with_range(1.0, desqueeze::MAX_FACTOR, 0.005);
    spin.set_digits(3);
    spin.set_value(d.factor.max(1.0));
    let s2 = set.clone();
    spin.connect_value_changed(move |s| {
        let v = s.value();
        s2(Box::new(move |d| {
            d.factor = if v < desqueeze::MIN_FACTOR { 1.0 } else { v };
            d.lens_name = None;
        }))
    });
    panel.append(&labelled("Exact squeeze", &spin));
    let cov = |c: Coverage| if c == Coverage::FullFrame { 0 } else { 1 };
    let cov_items = ["Full frame", "Super 35 / APS-C"];
    let s2 = set.clone();
    panel.append(&labelled(
        "Shot in",
        &dropdown(&cov_items, cov(d.footage_area), move |i| {
            s2(Box::new(move |d| {
                d.footage_area = if i == 0 {
                    Coverage::FullFrame
                } else {
                    Coverage::Super35
                }
            }))
        }),
    ));
    let s2 = set.clone();
    panel.append(&labelled(
        "Lens covers",
        &dropdown(&cov_items, cov(d.lens_coverage), move |i| {
            s2(Box::new(move |d| {
                d.lens_coverage = if i == 0 {
                    Coverage::FullFrame
                } else {
                    Coverage::Super35
                }
            }))
        }),
    ));
    let s2 = set.clone();
    panel.append(&labelled(
        "Make it",
        &dropdown(
            &["Wider (keep every line)", "Shorter (smaller files)"],
            if d.direction == Direction::StretchWidth {
                0
            } else {
                1
            },
            move |i| {
                s2(Box::new(move |d| {
                    d.direction = if i == 0 {
                        Direction::StretchWidth
                    } else {
                        Direction::SquashHeight
                    }
                }))
            },
        ),
    ));
    let mut crop_items: Vec<&str> = vec!["Keep the whole picture"];
    crop_items.extend(desqueeze::DELIVERY_ASPECTS.iter().map(|(n, _)| *n));
    let crop_sel = d
        .crop_to_aspect
        .and_then(|a| {
            desqueeze::DELIVERY_ASPECTS
                .iter()
                .position(|(_, x)| (x - a).abs() < 0.001)
        })
        .map(|i| i + 1)
        .unwrap_or(0);
    let s2 = set.clone();
    panel.append(&labelled(
        "Crop to",
        &dropdown(&crop_items, crop_sel, move |i| {
            s2(Box::new(move |d| {
                d.crop_to_aspect = if i == 0 {
                    None
                } else {
                    Some(desqueeze::DELIVERY_ASPECTS[i - 1].1)
                }
            }))
        }),
    ));
    let a = app.clone();
    panel.append(&slider(
        "Trim dark corners (%)",
        0.0,
        40.0,
        1.0,
        d.vignette_crop * 100.0,
        move |v| {
            a.edit_live(&format!("vig{id}"), true, move |p| {
                if let Some((_, c)) = p.find_mut(id) {
                    c.desqueeze.vignette_crop = v / 100.0;
                }
            });
        },
    ));
    for wmsg in d.warnings() {
        let l = note(&wmsg);
        l.add_css_class("warning");
        panel.append(&l);
    }
    // Workflow helpers (0.1.1).
    let same = {
        let s = app.state.borrow();
        s.project
            .video
            .clips
            .iter()
            .filter(|c| {
                c.id != id
                    && matches!(c.kind, ClipKind::Media { src_w: w2, src_h: h2, has_video: true, .. } if w2 == src_w && h2 == src_h)
            })
            .count()
    };
    if same > 0 && src_w > 0 {
        let b = gtk::Button::with_label(&format!(
            "Use on {same} other clip{} recorded at {src_w}×{src_h}",
            if same == 1 { "" } else { "s" }
        ));
        let a = app.clone();
        b.connect_clicked(move |_| {
            let n = a.edit(|p| crate::anamorphic::apply_to_matching(p, id));
            a.toast(&format!(
                "Lens applied to {n} clip{}",
                if n == 1 { "" } else { "s" }
            ));
        });
        panel.append(&b);
    }
    let is_project_lens = app.state.borrow().project.lens.as_ref() == Some(d);
    let pl = gtk::Button::with_label(if is_project_lens {
        "This is the project lens ✓"
    } else {
        "Use for every new clip (project lens)"
    });
    pl.set_sensitive(!is_project_lens && d.factor > 1.0);
    pl.set_tooltip_text(Some(
        "New video clips you add will arrive already desqueezed with this lens",
    ));
    let a = app.clone();
    let d3 = d.clone();
    pl.connect_clicked(move |_| {
        let d = d3.clone();
        a.edit(move |p| p.lens = Some(d));
        a.toast("Project lens set: new clips arrive desqueezed");
    });
    panel.append(&pl);
    if src_w > 0 && d.is_active() && app.state.borrow().project.canvas_auto {
        panel.append(&note(
            "The film's shape follows your first clip automatically.",
        ));
    }
    if src_w > 0 && d.is_active() {
        let g = d.geometry(src_w, src_h);
        panel.append(&note(&format!(
            "Result: {} × {} ({:.2}:1)",
            g.out_w,
            g.out_h,
            g.aspect()
        )));
        let use_b = gtk::Button::with_label("Make the whole film this shape");
        let a = app.clone();
        use_b.connect_clicked(move |_| {
            a.edit(|p| {
                let (w, h) = desqueeze::fit_within(g.out_w, g.out_h, 8192, 4320);
                p.canvas.width = w;
                p.canvas.height = h;
                p.canvas_auto = false;
            });
        });
        panel.append(&use_b);
    }
    let save_b = gtk::Button::with_label("Save as one of My lenses…");
    let a = app.clone();
    let d2 = d.clone();
    save_b.connect_clicked(move |_| super::dialogs::save_lens(&a, &d2));
    panel.append(&save_b);
}

fn sound_section(app: &Rc<App>, panel: &gtk::Box, clip: &crate::project::Clip, can_sync: bool) {
    let (id, volume, muted) = (clip.id, clip.volume * 100.0, clip.muted);
    let panel = &group(app, panel, "sound", "Sound");
    let a = app.clone();
    panel.append(&slider("Volume (%)", 0.0, 200.0, 5.0, volume, move |v| {
        let v = v / 100.0;
        a.edit_live(&format!("vol{id}"), true, move |p| {
            if let Some((_, c)) = p.find_mut(id) {
                c.volume = v;
            }
        });
    }));
    let mute = gtk::Switch::new();
    mute.set_active(muted);
    mute.set_valign(gtk::Align::Center);
    let a = app.clone();
    mute.connect_active_notify(move |s| {
        let m = s.is_active();
        a.edit(|p| {
            if let Some((_, c)) = p.find_mut(id) {
                c.muted = m;
            }
        });
    });
    panel.append(&labelled("Mute this clip", &mute));
    let fx = &clip.fx;
    let most = (clip.duration / 2.0).clamp(0.2, 10.0);
    panel.append(&fx_slider(
        app,
        id,
        "Sound fades in (seconds)",
        0.0,
        most,
        0.1,
        fx.sound_fade_in,
        |f, v| f.sound_fade_in = v,
    ));
    panel.append(&fx_slider(
        app,
        id,
        "Sound fades out (seconds)",
        0.0,
        most,
        0.1,
        fx.sound_fade_out,
        |f, v| f.sound_fade_out = v,
    ));
    let a = app.clone();
    let rv = switch(fx.remove_voice, move |v| {
        edit_clip(&a, id, |c| c.fx.remove_voice = v)
    });
    let row = labelled("Quieten the voice, keep the rest", &rv);
    row.set_tooltip_text(Some(
        "Takes out what is the same in both speakers, which is usually the talking. \
         Works on stereo music and films; a mono recording would go silent.",
    ));
    panel.append(&row);
    let mic = gtk::Button::with_label("Clean up noise with Phosphor Mic…");
    let a = app.clone();
    mic.connect_clicked(move |_| super::dialogs::phosphor_mic(&a));
    panel.append(&mic);
    if can_sync {
        let b = gtk::Button::with_label("Sync to camera sound");
        b.add_css_class("suggested-action");
        b.set_tooltip_text(Some(
            "Finds the clap (or any sharp sound) in both recordings and lines them up",
        ));
        let a = app.clone();
        b.connect_clicked(move |_| a.sync_clip(id, true));
        panel.append(&b);
        panel.append(&note(
            "Works best with a clapperboard or a hand clap near the start of both recordings.",
        ));
    }
}

fn title_section(app: &Rc<App>, panel: &gtk::Box, id: u64, spec: &TitleSpec, duration: f64) {
    let update = {
        let a = app.clone();
        Rc::new(
            move |key: &str, rebuild: bool, f: Box<dyn Fn(&mut TitleSpec)>| {
                a.edit_live(&format!("title{id}{key}"), rebuild, move |p| {
                    if let Some((
                        _,
                        crate::project::Clip {
                            kind: ClipKind::Title(t),
                            ..
                        },
                    )) = p.find_mut(id)
                    {
                        f(t);
                    }
                });
            },
        )
    };
    panel.append(&heading(if spec.kind == TitleKind::Credits {
        "Credits"
    } else {
        "Title card"
    }));
    let buf = gtk::TextBuffer::new(None);
    buf.set_text(&spec.text);
    let tv = gtk::TextView::with_buffer(&buf);
    tv.set_wrap_mode(gtk::WrapMode::WordChar);
    tv.set_height_request(if spec.kind == TitleKind::Credits {
        160
    } else {
        70
    });
    tv.add_css_class("card");
    tv.set_left_margin(8);
    tv.set_top_margin(6);
    let u = update.clone();
    buf.connect_changed(move |b| {
        let t = b.text(&b.start_iter(), &b.end_iter(), false).to_string();
        u("text", true, Box::new(move |s| s.text = t.clone()));
    });
    panel.append(&tv);

    let fd = gtk::FontDialog::new();
    fd.set_title("Choose a font");
    let fb = gtk::FontDialogButton::new(Some(fd));
    fb.set_level(gtk::FontLevel::Family);
    fb.set_font_desc(&gtk::pango::FontDescription::from_string(&spec.font_family));
    let u = update.clone();
    fb.connect_font_desc_notify(move |b| {
        if let Some(fam) = b.font_desc().and_then(|d| d.family()) {
            let fam = fam.to_string();
            u("font", true, Box::new(move |s| s.font_family = fam.clone()));
        }
    });
    panel.append(&labelled("Font (every installed font)", &fb));
    let u = update.clone();
    panel.append(&slider(
        "Size",
        2.0,
        30.0,
        0.5,
        spec.size * 100.0,
        move |v| {
            u("size", true, Box::new(move |s| s.size = v / 100.0));
        },
    ));
    let style = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let bold = gtk::ToggleButton::with_label("Bold");
    bold.set_active(spec.bold);
    let u = update.clone();
    bold.connect_toggled(move |b| {
        let v = b.is_active();
        u("bold", true, Box::new(move |s| s.bold = v));
    });
    let italic = gtk::ToggleButton::with_label("Italic");
    italic.set_active(spec.italic);
    let u = update.clone();
    italic.connect_toggled(move |b| {
        let v = b.is_active();
        u("italic", true, Box::new(move |s| s.italic = v));
    });
    style.append(&bold);
    style.append(&italic);
    panel.append(&style);

    let color_btn = |argb: u32, f: Box<dyn Fn(u32)>| {
        let b = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::new()));
        let c = gtk::gdk::RGBA::new(
            ((argb >> 16) & 0xff) as f32 / 255.0,
            ((argb >> 8) & 0xff) as f32 / 255.0,
            (argb & 0xff) as f32 / 255.0,
            ((argb >> 24) & 0xff) as f32 / 255.0,
        );
        b.set_rgba(&c);
        b.connect_rgba_notify(move |b| {
            let c = b.rgba();
            let v = ((c.alpha() * 255.0) as u32) << 24
                | ((c.red() * 255.0) as u32) << 16
                | ((c.green() * 255.0) as u32) << 8
                | (c.blue() * 255.0) as u32;
            f(v);
        });
        b
    };
    let u = update.clone();
    panel.append(&labelled(
        "Text colour",
        &color_btn(
            spec.color,
            Box::new(move |v| u("color", true, Box::new(move |s| s.color = v))),
        ),
    ));
    let u = update.clone();
    panel.append(&labelled(
        "Background",
        &color_btn(
            spec.background,
            Box::new(move |v| u("bg", true, Box::new(move |s| s.background = v))),
        ),
    ));
    let u = update.clone();
    panel.append(&labelled(
        "Across",
        &dropdown(
            &["Left", "Centre", "Right"],
            spec.halign as usize,
            move |i| {
                u(
                    "halign",
                    true,
                    Box::new(move |s| s.halign = [HAlign::Left, HAlign::Center, HAlign::Right][i]),
                )
            },
        ),
    ));
    let u = update.clone();
    panel.append(&labelled(
        "Dark box behind the words",
        &switch(spec.boxed, move |v| {
            u("boxed", true, Box::new(move |s| s.boxed = v))
        }),
    ));
    if spec.kind == TitleKind::Credits {
        let a = app.clone();
        let s2 = spec.clone();
        panel.append(&slider(
            "Scroll speed",
            1.0,
            60.0,
            0.5,
            spec.credits_speed(duration) * 100.0,
            move |v| {
                let len = s2.credits_length(v / 100.0);
                a.edit_live(&format!("credits{id}"), true, move |p| {
                    let _ = crate::edit::set_duration(p, id, len);
                });
            },
        ));
    }
    if spec.kind == TitleKind::Card {
        let u = update.clone();
        panel.append(&labelled(
            "Up/down",
            &dropdown(
                &["Top", "Middle", "Bottom"],
                spec.valign as usize,
                move |i| {
                    u(
                        "valign",
                        true,
                        Box::new(move |s| {
                            s.valign = [VAlign::Top, VAlign::Center, VAlign::Bottom][i]
                        }),
                    )
                },
            ),
        ));
        let labels: Vec<&str> = Animation::ALL.iter().map(|a| a.label()).collect();
        let cur = Animation::ALL
            .iter()
            .position(|a| *a == spec.animation)
            .unwrap_or(0);
        let u = update.clone();
        panel.append(&labelled(
            "Animation",
            &dropdown(&labels, cur, move |i| {
                u(
                    "anim",
                    true,
                    Box::new(move |s| s.animation = Animation::ALL[i]),
                )
            }),
        ));
        panel.append(&note(
            "Phosphor can set this too: \"animate the title so it rises in\".",
        ));
    }
    let a = app.clone();
    panel.append(&slider(
        "How long (seconds)",
        1.0,
        120.0,
        0.5,
        duration,
        move |v| {
            a.edit_live(&format!("tdur{id}"), true, move |p| {
                let _ = crate::edit::set_duration(p, id, v);
            });
        },
    ));
    let _ = (gio::Cancellable::NONE, glib::Propagation::Stop);
}
