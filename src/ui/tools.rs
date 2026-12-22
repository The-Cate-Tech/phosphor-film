// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The strip of tools on the left and the panel each one opens: Text,
//! Captions, Effects, Transitions, Sounds, Shape, Assistant. They act on the
//! selected clip, or on whatever is under the playhead when none is.

use super::dialogs::{self, Folder};
use super::App;
use crate::brain::{Brain, Turn};
use crate::commands::Command;
use crate::ears::Cancel;
use crate::fx::{Behind, Motion, TransitionKind};
use crate::grade::Style;
use crate::project::{ClipKind, TrackRef};
use adw::prelude::*;
use gst::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Text,
    Captions,
    Effects,
    Transitions,
    Sounds,
    Shape,
    Assistant,
}

const TOOLS: [(Tool, &str, &str, &str); 7] = [
    (
        Tool::Text,
        "Text",
        "pf-text-symbolic",
        "Titles, name labels, words and credits",
    ),
    (
        Tool::Captions,
        "Captions",
        "pf-captions-symbolic",
        "What's being said, written on the picture",
    ),
    (
        Tool::Effects,
        "Effects",
        "pf-effects-symbolic",
        "Styles, VHS, movement and more",
    ),
    (
        Tool::Transitions,
        "Transitions",
        "pf-transitions-symbolic",
        "How one scene becomes the next",
    ),
    (
        Tool::Sounds,
        "Sounds",
        "pf-sounds-symbolic",
        "Music and sound effects",
    ),
    (
        Tool::Shape,
        "Shape",
        "pf-shape-symbolic",
        "Widescreen, Shorts, square",
    ),
    (
        Tool::Assistant,
        "Assistant",
        "pf-assistant-symbolic",
        "Ask a model on this computer",
    ),
];

/// One message in the assistant's chat.
struct Said {
    turn: Turn,
    proposals: Vec<Command>,
    applied: bool,
    note: String,
}

#[derive(Default)]
pub struct Tools {
    open: Cell<Option<Tool>>,
    panel: OnceCell<gtk::ScrolledWindow>,
    buttons: RefCell<Vec<(Tool, gtk::ToggleButton)>>,
    /// Which project state the caption list was drawn for.
    drawn: RefCell<Vec<crate::captions::Caption>>,
    language: Cell<u32>,
    engine: Cell<u32>,
    listening: RefCell<Option<Cancel>>,
    heard: RefCell<String>,
    brain: RefCell<Option<Arc<Brain>>>,
    loading: Cell<bool>,
    thinking: Cell<bool>,
    look: Cell<bool>,
    chat: RefCell<Vec<Said>>,
    draft: RefCell<String>,
    trans_secs: Cell<f64>,
    player: RefCell<Option<gst::Element>>,
}

pub fn build(app: &Rc<App>) -> (gtk::Box, gtk::ScrolledWindow) {
    app.tools.trans_secs.set(1.0);
    app.tools.language.set(1);
    let rail = gtk::Box::new(gtk::Orientation::Vertical, 2);
    rail.add_css_class("phosphor-rail");
    rail.set_margin_top(6);
    rail.set_margin_start(4);
    rail.set_margin_end(4);
    for (tool, name, icon, tip) in TOOLS {
        let b = gtk::ToggleButton::new();
        b.add_css_class("flat");
        b.set_tooltip_text(Some(tip));
        let bx = gtk::Box::new(gtk::Orientation::Vertical, 2);
        bx.append(&gtk::Image::from_icon_name(icon));
        let l = gtk::Label::new(Some(name));
        l.add_css_class("caption");
        bx.append(&l);
        b.set_child(Some(&bx));
        let a = app.clone();
        b.connect_clicked(move |b| {
            let on = b.is_active();
            a.tools.open.set(on.then_some(tool));
            rebuild(&a);
        });
        rail.append(&b);
        app.tools.buttons.borrow_mut().push((tool, b));
    }
    let panel = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .width_request(300)
        .visible(false)
        .build();
    let _ = app.tools.panel.set(panel.clone());
    (rail, panel)
}

pub fn show(app: &Rc<App>, t: Tool) {
    app.tools.open.set(Some(t));
    rebuild(app);
}

/// After an edit: only panels that show project data need drawing again.
pub fn refresh(app: &Rc<App>) {
    let stale = match app.tools.open.get() {
        Some(Tool::Captions) => *app.tools.drawn.borrow() != app.state.borrow().project.captions,
        Some(Tool::Shape) => true,
        _ => false,
    };
    if stale {
        rebuild(app);
    }
}

pub fn shutdown(app: &Rc<App>) {
    if let Some(c) = app.tools.listening.borrow().as_ref() {
        c.cancel();
    }
    stop_sound(app);
    app.tools.brain.borrow_mut().take();
}

pub fn rebuild(app: &Rc<App>) {
    let Some(panel) = app.tools.panel.get() else {
        return;
    };
    let open = app.tools.open.get();
    for (t, b) in app.tools.buttons.borrow().iter() {
        b.set_active(open == Some(*t));
    }
    panel.set_visible(open.is_some());
    let Some(t) = open else { return };
    let at = panel.vadjustment().value();
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 10);
    bx.set_margin_top(12);
    bx.set_margin_bottom(12);
    bx.set_margin_start(12);
    bx.set_margin_end(12);
    match t {
        Tool::Text => text(app, &bx),
        Tool::Captions => captions(app, &bx),
        Tool::Effects => effects(app, &bx),
        Tool::Transitions => transitions(app, &bx),
        Tool::Sounds => sounds(app, &bx),
        Tool::Shape => shape(app, &bx),
        Tool::Assistant => assistant(app, &bx),
    }
    panel.set_child(Some(&bx));
    if let Some(e) = find_named(bx.upcast_ref(), "ask") {
        e.grab_focus();
    }
    let p = panel.clone();
    glib::idle_add_local_once(move || {
        let a = p.vadjustment();
        a.set_value(if t == Tool::Assistant { a.upper() } else { at });
    });
}

fn heading(b: &gtk::Box, t: &str) {
    let l = gtk::Label::new(Some(t));
    l.add_css_class("title-4");
    l.set_xalign(0.0);
    b.append(&l);
}

fn note(b: &gtk::Box, t: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(t));
    l.add_css_class("dim-label");
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    l.set_xalign(0.0);
    b.append(&l);
    l
}

/// A two-line button: what it is and what it's for.
fn card(name: &str, what: &str) -> gtk::Button {
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 2);
    for (t, class) in [(name, "heading"), (what, "dim-label")] {
        let l = gtk::Label::new(Some(t));
        l.add_css_class(class);
        if class == "dim-label" {
            l.add_css_class("phosphor-plain");
        }
        l.set_xalign(0.0);
        l.set_wrap(true);
        bx.append(&l);
    }
    let b = gtk::Button::new();
    b.set_child(Some(&bx));
    b
}

/// The clip a panel's button should act on.
fn target(app: &Rc<App>, picture: bool) -> Option<u64> {
    let s = app.state.borrow();
    let ok = |c: &crate::project::Clip| {
        !picture
            || !matches!(
                c.kind,
                ClipKind::Media {
                    has_video: false,
                    ..
                }
            )
    };
    if let Some((_, c)) = s.selected_clip.and_then(|id| s.project.find(id)) {
        if ok(c) {
            return Some(c.id);
        }
    }
    let t = s.playhead;
    s.project
        .video
        .clips
        .iter()
        .rev()
        .find(|c| ok(c) && c.start <= t && t <= c.end())
        .map(|c| c.id)
}

fn on_target(app: &Rc<App>, f: impl FnOnce(&mut crate::project::Clip)) {
    let Some(id) = target(app, true) else {
        app.toast("Click a scene on the timeline first");
        return;
    };
    app.edit(|p| {
        if let Some((_, c)) = p.find_mut(id) {
            f(c);
        }
    });
    if app.state.borrow().selected_clip != Some(id) {
        app.state.borrow_mut().selected_clip = Some(id);
        app.refresh_all();
    }
}

// ------------------------------------------------------------------- text

fn text(app: &Rc<App>, b: &gtk::Box) {
    heading(b, "Text");
    note(b, "Click one to add it at the playhead, or drag it onto the timeline. Then change the words, font and colours on the right.");
    for (i, (name, what, _, _, _)) in crate::titles::templates().into_iter().enumerate() {
        let c = card(name, what);
        let a = app.clone();
        c.connect_clicked(move |_| {
            let (_, _, spec, over, secs) = crate::titles::templates().remove(i);
            let at = {
                let s = a.state.borrow();
                let end = s.project.video.end();
                match (spec.kind, over) {
                    // Credits belong at the end, an opening card at the start.
                    (crate::titles::TitleKind::Credits, false) => end,
                    (crate::titles::TitleKind::Credits, true) => (end - secs).max(0.0),
                    (_, false) if i == 0 => 0.0,
                    _ => s.playhead,
                }
            };
            a.add_title(spec, at, secs);
            a.seek((at + 0.1 * secs).min(at + 1.5), true);
        });
        let d = gtk::DragSource::new();
        d.set_actions(gdk::DragAction::COPY);
        d.connect_prepare(move |_, _, _| {
            Some(gdk::ContentProvider::for_value(
                &format!("title:{i}").to_value(),
            ))
        });
        c.add_controller(d);
        b.append(&c);
    }
}

// --------------------------------------------------------------- captions

fn captions(app: &Rc<App>, b: &gtk::Box) {
    heading(b, "Captions");
    let (caps, style, speech) = {
        let s = app.state.borrow();
        (
            s.project.captions.clone(),
            s.project.caption_style.clone(),
            s.settings.speech_model.clone(),
        )
    };
    *app.tools.drawn.borrow_mut() = caps.clone();
    let found = crate::engines::ears(speech.as_deref().map(Path::new));
    if let Some(c) = app.tools.listening.borrow().as_ref() {
        note(b, "Listening to your film…");
        let l = note(b, &app.tools.heard.borrow());
        l.set_widget_name("heard");
        let stop = gtk::Button::with_label("Stop");
        let c = c.clone();
        stop.connect_clicked(move |_| c.cancel());
        b.append(&stop);
    } else if found.is_empty() {
        note(b, crate::engines::NO_EARS);
    } else {
        let names: Vec<&str> = crate::ears::LANGUAGES.iter().map(|l| l.0).collect();
        let lang = gtk::DropDown::from_strings(&names);
        lang.set_selected(app.tools.language.get());
        let a = app.clone();
        lang.connect_selected_notify(move |d| a.tools.language.set(d.selected()));
        b.append(&super::inspector_labelled("Spoken language", &lang));
        let labels: Vec<String> = found.iter().map(|e| e.label()).collect();
        let eng =
            gtk::DropDown::from_strings(&labels.iter().map(|s| s.as_str()).collect::<Vec<_>>());
        eng.set_selected(app.tools.engine.get().min(found.len() as u32 - 1));
        let a = app.clone();
        eng.connect_selected_notify(move |d| a.tools.engine.set(d.selected()));
        b.append(&eng);
        let go = gtk::Button::with_label("Listen and write captions");
        go.add_css_class("suggested-action");
        go.set_tooltip_text(Some("Runs on this computer. Nothing is uploaded."));
        let a = app.clone();
        go.connect_clicked(move |_| {
            let e = found[(eng.selected() as usize).min(found.len() - 1)].clone();
            let l = crate::ears::LANGUAGES[lang.selected() as usize].1;
            listen(&a, e, l);
        });
        b.append(&go);
        note(
            b,
            "Written by a model: read them through and fix what it misheard.",
        );
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let add = gtk::Button::with_label("Add one here");
    add.set_tooltip_text(Some("A caption at the playhead"));
    let a = app.clone();
    add.connect_clicked(move |_| {
        let at = a.state.borrow().playhead;
        a.edit(|p| {
            let next = p
                .captions
                .iter()
                .map(|c| c.start)
                .filter(|s| *s > at + 0.01)
                .fold(f64::INFINITY, f64::min);
            p.captions.push(crate::captions::Caption {
                start: at,
                end: (at + 2.5).min(next).max(at + 0.3),
                text: "New caption".into(),
            });
            p.captions.sort_by(|a, b| a.start.total_cmp(&b.start));
        });
    });
    let open = gtk::Button::with_label("Open .srt");
    let a = app.clone();
    open.connect_clicked(move |_| {
        let a2 = a.clone();
        dialogs::pick_file(&a, "Open captions", "Captions", &["*.srt"], move |p| {
            // Old .srt files are often not UTF-8; keep what can be read.
            let r = std::fs::read(&p)
                .map_err(|e| e.to_string())
                .and_then(|t| crate::captions::from_srt(&String::from_utf8_lossy(&t)));
            match r {
                Ok(c) => {
                    let n = c.len();
                    a2.edit(|p| p.captions = c);
                    a2.toast(&format!("{n} captions added"));
                }
                Err(e) => a2.toast(&format!("Couldn't read those captions: {e}")),
            }
        });
    });
    let save = gtk::Button::with_label("Save .srt");
    save.set_sensitive(!caps.is_empty());
    let a = app.clone();
    save.connect_clicked(move |_| dialogs::save_srt(&a));
    for x in [&add, &open, &save] {
        x.set_hexpand(true);
        row.append(x);
    }
    b.append(&row);

    // Looks.
    let burn = gtk::Switch::new();
    burn.set_active(style.burn_in);
    burn.set_valign(gtk::Align::Center);
    let a = app.clone();
    burn.connect_active_notify(move |s| {
        let v = s.is_active();
        a.edit(|p| p.caption_style.burn_in = v);
    });
    b.append(&super::inspector_labelled(
        "Draw them on the picture",
        &burn,
    ));
    let boxed = gtk::Switch::new();
    boxed.set_active(style.boxed);
    boxed.set_valign(gtk::Align::Center);
    let a = app.clone();
    boxed.connect_active_notify(move |s| {
        let v = s.is_active();
        a.edit(|p| p.caption_style.boxed = v);
    });
    b.append(&super::inspector_labelled("Dark box behind", &boxed));
    let mk =
        |name: &str, lo: f64, hi: f64, v: f64, set: fn(&mut crate::captions::CaptionStyle, f64)| {
            let s = gtk::Scale::with_range(gtk::Orientation::Horizontal, lo, hi, 0.005);
            s.set_value(v);
            s.set_width_request(150);
            let a = app.clone();
            let key = format!("cap{name}");
            s.connect_value_changed(move |s| {
                let v = s.value();
                a.edit_live(&key, true, move |p| set(&mut p.caption_style, v));
            });
            super::inspector_labelled(name, &s)
        };
    b.append(&mk("Size", 0.025, 0.12, style.size, |s, v| s.size = v));
    b.append(&mk(
        "Height on screen",
        0.05,
        0.95,
        style.position,
        |s, v| s.position = v,
    ));
    let c = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::new()));
    c.set_rgba(&gdk::RGBA::new(
        ((style.color >> 16) & 255) as f32 / 255.0,
        ((style.color >> 8) & 255) as f32 / 255.0,
        (style.color & 255) as f32 / 255.0,
        1.0,
    ));
    let a = app.clone();
    c.connect_rgba_notify(move |b| {
        let c = b.rgba();
        let v = 0xFF00_0000
            | ((c.red() * 255.0) as u32) << 16
            | ((c.green() * 255.0) as u32) << 8
            | (c.blue() * 255.0) as u32;
        a.edit(|p| p.caption_style.color = v);
    });
    b.append(&super::inspector_labelled("Colour", &c));

    if caps.is_empty() {
        return;
    }
    b.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    // A thousand rows would be slow to build; long films page by playhead.
    let ph = app.state.borrow().playhead;
    const SHOWN: usize = 120;
    let from = if caps.len() > SHOWN {
        caps.partition_point(|c| c.end < ph)
            .saturating_sub(10)
            .min(caps.len() - SHOWN)
    } else {
        0
    };
    if caps.len() > SHOWN {
        note(
            b,
            &format!(
                "Showing {} to {} of {}. Move the playhead and open this panel again for others.",
                from + 1,
                from + SHOWN,
                caps.len()
            ),
        );
    }
    for (i, c) in caps.iter().enumerate().skip(from).take(SHOWN) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let t =
            gtk::Button::with_label(&format!("{}:{:04.1}", c.start as u64 / 60, c.start % 60.0));
        t.add_css_class("flat");
        t.set_tooltip_text(Some("Go there"));
        let (a, at) = (app.clone(), c.start);
        t.connect_clicked(move |_| a.seek(at + 0.02, true));
        let e = gtk::Entry::new();
        e.set_text(&c.text.replace('\n', " "));
        e.set_hexpand(true);
        let a = app.clone();
        e.connect_changed(move |e| {
            let v = e.text().to_string();
            // The list keeps its rows while you type, so remember what it shows.
            if let Some(d) = a.tools.drawn.borrow_mut().get_mut(i) {
                d.text = v.clone();
            }
            a.edit_live(&format!("caption{i}"), true, move |p| {
                if let Some(c) = p.captions.get_mut(i) {
                    c.text = v;
                }
            });
        });
        let x = gtk::Button::from_icon_name("pf-delete-symbolic");
        x.add_css_class("flat");
        x.set_tooltip_text(Some("Remove this caption"));
        let a = app.clone();
        x.connect_clicked(move |_| {
            a.edit(|p| {
                if i < p.captions.len() {
                    p.captions.remove(i);
                }
            });
        });
        row.append(&t);
        row.append(&e);
        row.append(&x);
        b.append(&row);
    }
    let clear = gtk::Button::with_label("Remove all captions");
    let a = app.clone();
    clear.connect_clicked(move |_| {
        a.edit(|p| p.captions.clear());
    });
    b.append(&clear);
}

fn listen(app: &Rc<App>, ears: crate::engines::Ears, lang: &'static str) {
    let p = app.state.borrow().project.clone();
    if p.duration() <= 0.0 {
        app.toast("Add something with talking in it first");
        return;
    }
    app.engine.borrow().pause();
    let cancel = Cancel::default();
    *app.tools.listening.borrow_mut() = Some(cancel.clone());
    *app.tools.heard.borrow_mut() = "Getting the sound ready…".into();
    rebuild(app);
    let (tx, rx) = std::sync::mpsc::channel::<(f64, String)>();
    let job = gio::spawn_blocking(move || {
        crate::ears::listen(&p, &ears, lang, &cancel, |f, words| {
            let _ = tx.send((f, words.trim().to_string()));
        })
    });
    // Show the newest words while it works.
    let a = app.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
        if a.tools.listening.borrow().is_none() {
            return glib::ControlFlow::Break;
        }
        if let Some((f, w)) = rx.try_iter().last() {
            let t = if w.is_empty() {
                "Getting the sound ready…".to_string()
            } else {
                format!("{:.0}%  “{w}”", f * 100.0)
            };
            *a.tools.heard.borrow_mut() = t.clone();
            if let Some(l) = a
                .tools
                .panel
                .get()
                .and_then(|p| find_named(p.upcast_ref(), "heard"))
                .and_downcast::<gtk::Label>()
            {
                l.set_text(&t);
            }
        }
        glib::ControlFlow::Continue
    });
    let a = app.clone();
    glib::spawn_future_local(async move {
        let r = job.await;
        *a.tools.listening.borrow_mut() = None;
        match r {
            Ok(Ok(c)) if c.is_empty() => a.toast("The model didn't hear any words"),
            Ok(Ok(c)) => {
                let n = c.len();
                a.edit(|p| p.captions = c);
                a.toast(&format!(
                    "{n} captions written. Undo brings the old ones back."
                ));
            }
            Ok(Err(e)) if e == "stopped" => {}
            Ok(Err(e)) => a.toast(&format!("Couldn't write captions: {e}")),
            Err(_) => a.toast("Couldn't write captions"),
        }
        rebuild(&a);
    });
}

fn find_named(w: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if w.widget_name() == name {
        return Some(w.clone());
    }
    let mut c = w.first_child();
    while let Some(x) = c {
        if let Some(f) = find_named(&x, name) {
            return Some(f);
        }
        c = x.next_sibling();
    }
    None
}

// ---------------------------------------------------------------- effects

fn grid(b: &gtk::Box) -> gtk::FlowBox {
    let f = gtk::FlowBox::new();
    f.set_selection_mode(gtk::SelectionMode::None);
    f.set_max_children_per_line(2);
    f.set_min_children_per_line(2);
    f.set_homogeneous(true);
    f.set_row_spacing(6);
    f.set_column_spacing(6);
    b.append(&f);
    f
}

/// Let a grid button's name take two lines instead of widening the panel.
fn wrap(b: &gtk::Button) {
    if let Some(l) = b.child().and_downcast::<gtk::Label>() {
        l.set_wrap(true);
        l.set_max_width_chars(12);
        l.set_justify(gtk::Justification::Center);
    }
}

fn effects(app: &Rc<App>, b: &gtk::Box) {
    heading(b, "Effects");
    note(b, "Click a scene on the timeline, then an effect. Clicking the same one again takes it off. Fine-tune on the right.");
    let button = |f: &gtk::FlowBox, name: &str, act: Box<dyn Fn(&mut crate::project::Clip)>| {
        let x = gtk::Button::with_label(name);
        wrap(&x);
        let a = app.clone();
        x.connect_clicked(move |_| on_target(&a, |c| act(c)));
        f.append(&x);
    };
    let f = grid(b);
    for s in Style::ALL.into_iter().skip(1) {
        button(
            &f,
            s.label(),
            Box::new(move |c| {
                c.grade.style = if c.grade.style == s { Style::None } else { s };
            }),
        );
    }
    type Fx = (&'static str, fn(&mut crate::fx::Spatial));
    let list: [Fx; 5] = [
        ("VHS tape", |s| s.vhs = if s.vhs > 0.0 { 0.0 } else { 70.0 }),
        ("Film grain", |s| {
            s.grain = if s.grain > 0.0 { 0.0 } else { 35.0 }
        }),
        ("Dark corners", |s| {
            s.vignette = if s.vignette > 0.0 { 0.0 } else { 55.0 }
        }),
        ("Blur", |s| s.blur = if s.blur > 0.0 { 0.0 } else { 40.0 }),
        ("White flash", |s| s.flash = !s.flash),
    ];
    for (name, act) in list {
        button(&f, name, Box::new(move |c| act(&mut c.fx.spatial)));
    }
    for m in Motion::ALL.into_iter().skip(1) {
        button(
            &f,
            m.label(),
            Box::new(move |c| {
                c.fx.motion = if c.fx.motion == m { Motion::None } else { m };
            }),
        );
    }
    let g = gtk::Button::with_label("Take out the green screen");
    g.add_css_class("suggested-action");
    let a = app.clone();
    g.connect_clicked(move |_| match target(&a, true) {
        Some(id) => {
            a.state.borrow_mut().selected_clip = Some(id);
            super::inspector::green_screen(&a, id);
        }
        None => a.toast("Click the scene with the green screen first"),
    });
    b.append(&g);
    let r = gtk::Button::with_label("Take every effect off");
    let a = app.clone();
    r.connect_clicked(move |_| {
        on_target(&a, |c| {
            c.fx.spatial = Default::default();
            c.fx.motion = Motion::None;
            c.grade.style = Style::None;
        })
    });
    b.append(&r);
}

// ------------------------------------------------------------ transitions

pub fn put_transition(app: &Rc<App>, id: u64, kind: Option<TransitionKind>, secs: f64) {
    match app.edit(|p| crate::edit::set_transition(p, id, kind, secs)) {
        Ok(got) if kind.is_some() && got + 0.01 < secs => app.toast(&format!(
            "{got:.1} s is the most these two scenes have room for"
        )),
        Ok(_) => {}
        Err(e) => app.toast(&e),
    }
}

fn transitions(app: &Rc<App>, b: &gtk::Box) {
    heading(b, "Transitions");
    note(b, "Goes on the cut nearest the playhead, or in front of the scene you've selected. The two scenes overlap, so the film gets shorter by that much.");
    let spin = gtk::SpinButton::with_range(0.1, 5.0, 0.1);
    spin.set_digits(1);
    spin.set_value(app.tools.trans_secs.get());
    let a = app.clone();
    spin.connect_value_changed(move |s| a.tools.trans_secs.set(s.value()));
    b.append(&super::inspector_labelled("Seconds", &spin));
    let pick = |app: &Rc<App>| -> Option<u64> {
        let s = app.state.borrow();
        let v = &s.project.video.clips;
        if v.len() < 2 {
            return None;
        }
        if let Some(i) = v.iter().position(|c| Some(c.id) == s.selected_clip) {
            // The first scene has nothing before it: use the cut after it.
            return Some(v[i.max(1)].id);
        }
        v.iter()
            .skip(1)
            .min_by(|a, b| {
                (a.start - s.playhead)
                    .abs()
                    .total_cmp(&(b.start - s.playhead).abs())
            })
            .map(|c| c.id)
    };
    let f = grid(b);
    for k in TransitionKind::ALL {
        let x = gtk::Button::with_label(k.label());
        wrap(&x);
        let a = app.clone();
        x.connect_clicked(move |_| match pick(&a) {
            Some(id) => {
                put_transition(&a, id, Some(k), a.tools.trans_secs.get());
                let at = a.state.borrow().project.find(id).map(|(_, c)| c.start);
                if let Some(t) = at {
                    a.seek((t - 0.5).max(0.0), true);
                }
            }
            None => a.toast("A transition needs two scenes next to each other"),
        });
        f.append(&x);
    }
    let all = gtk::Button::with_label("Crossfade every cut");
    let a = app.clone();
    all.connect_clicked(move |_| {
        let secs = a.tools.trans_secs.get();
        let n = a.edit(|p| {
            let ids: Vec<u64> = p.video.clips.iter().skip(1).map(|c| c.id).collect();
            ids.into_iter()
                .filter(|id| {
                    crate::edit::set_transition(p, *id, Some(TransitionKind::Crossfade), secs)
                        .is_ok()
                })
                .count()
        });
        a.toast(&format!("{n} crossfades added"));
    });
    b.append(&all);
    let none = gtk::Button::with_label("Back to straight cuts");
    let a = app.clone();
    none.connect_clicked(move |_| {
        a.edit(|p| {
            let ids: Vec<u64> = p.video.clips.iter().skip(1).map(|c| c.id).collect();
            for id in ids {
                let _ = crate::edit::set_transition(p, id, None, 0.0);
            }
        });
    });
    b.append(&none);
}

// ----------------------------------------------------------------- sounds

fn stop_sound(app: &Rc<App>) {
    if let Some(p) = app.tools.player.borrow_mut().take() {
        let _ = p.set_state(gst::State::Null);
    }
}

fn hear(app: &Rc<App>, path: &Path) {
    stop_sound(app);
    let uri = crate::media::to_uri(path);
    let Ok(p) = gst::ElementFactory::make("playbin3").build() else {
        return;
    };
    p.set_property("uri", uri);
    if let Ok(f) = gst::ElementFactory::make("fakesink").build() {
        p.set_property("video-sink", f);
    }
    let _ = p.set_state(gst::State::Playing);
    *app.tools.player.borrow_mut() = Some(p);
}

fn sounds(app: &Rc<App>, b: &gtk::Box) {
    heading(b, "Sounds");
    note(b, "Click ▶ to hear one. The name adds it at the playhead.");
    let (music, mine) = {
        let s = app.state.borrow();
        (s.settings.music_dir.clone(), s.settings.effects_dir.clone())
    };
    let list = |b: &gtk::Box, files: Vec<PathBuf>, lane: TrackRef| {
        const MOST: usize = 200;
        let more = files.len().saturating_sub(MOST);
        for p in files.into_iter().take(MOST) {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let play = gtk::Button::from_icon_name("pf-play-symbolic");
            play.add_css_class("flat");
            play.set_tooltip_text(Some("Listen"));
            let (a, p2) = (app.clone(), p.clone());
            play.connect_clicked(move |_| hear(&a, &p2));
            let add = gtk::Button::with_label(&crate::library::nice_name(&p));
            add.add_css_class("flat");
            add.set_hexpand(true);
            if let Some(l) = add.child().and_downcast::<gtk::Label>() {
                l.set_xalign(0.0);
                l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            }
            let a = app.clone();
            add.connect_clicked(move |_| {
                stop_sound(&a);
                let at = a.state.borrow().playhead;
                a.import(vec![p.clone()], lane, at);
            });
            row.append(&play);
            row.append(&add);
            b.append(&row);
        }
        if more > 0 {
            note(b, &format!("and {more} more in that folder"));
        }
    };
    let stop = gtk::Button::with_label("Stop listening");
    let a = app.clone();
    stop.connect_clicked(move |_| stop_sound(&a));
    b.append(&stop);
    for (name, dir, which, lane, hint) in [
        (
            "My music",
            music,
            Folder::Music,
            TrackRef::Audio(1),
            "Pick a folder. Use music you have the right to use: YouTube and X check.",
        ),
        (
            "My sound effects",
            mine,
            Folder::Effects,
            TrackRef::Audio(0),
            "Pick a folder of your own effects.",
        ),
    ] {
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let l = gtk::Label::new(Some(name));
        l.add_css_class("heading");
        l.set_xalign(0.0);
        l.set_hexpand(true);
        let c = gtk::Button::from_icon_name("pf-open-symbolic");
        c.add_css_class("flat");
        c.set_tooltip_text(Some("Choose the folder"));
        let a = app.clone();
        c.connect_clicked(move |_| dialogs::pick_folder(&a, which));
        h.append(&l);
        h.append(&c);
        b.append(&h);
        match dir {
            Some(d) => {
                let f = crate::library::files_in(Path::new(&d), crate::library::SOUND_EXTS);
                if f.is_empty() {
                    note(b, "There are no sound files in that folder.");
                }
                list(b, f, lane);
            }
            None => {
                note(b, hint);
            }
        }
    }
    let l = gtk::Label::new(Some("Phosphor sound effects"));
    l.add_css_class("heading");
    l.set_xalign(0.0);
    b.append(&l);
    match crate::library::basic_sounds(&crate::library::dir()) {
        Ok(f) => list(b, f, TrackRef::Audio(0)),
        Err(e) => {
            note(b, &format!("Couldn't make the sound effects: {e}"));
        }
    }
    note(
        b,
        "Made by Film itself. Use them anywhere, no credit needed.",
    );
}

/// Backgrounds to offer: the built-in ones (painted once), then your folder.
pub fn backgrounds(app: &App) -> Vec<PathBuf> {
    let d = crate::library::dir().join("backgrounds");
    let mut v = Vec::new();
    if std::fs::create_dir_all(&d).is_ok() {
        for (i, (name, _)) in crate::library::BACKGROUNDS.iter().enumerate() {
            let p = d.join(format!("{name}.png"));
            if !p.exists() {
                let (w, h) = (crate::library::BG_W, crate::library::BG_H);
                let px = crate::library::paint_background(i, w, h);
                let t = gdk::MemoryTexture::new(
                    w as i32,
                    h as i32,
                    gdk::MemoryFormat::R8g8b8,
                    &glib::Bytes::from_owned(px),
                    w * 3,
                );
                if t.save_to_png(&p).is_err() {
                    continue;
                }
            }
            v.push(p);
        }
    }
    if let Some(m) = &app.state.borrow().settings.backgrounds_dir {
        let exts: Vec<&str> = crate::media::IMAGE_EXTS
            .iter()
            .chain(crate::library::VIDEO_EXTS)
            .copied()
            .collect();
        v.extend(crate::library::files_in(Path::new(m), &exts));
    }
    v
}

// ------------------------------------------------------------------ shape

fn shape(app: &Rc<App>, b: &gtk::Box) {
    heading(b, "Shape");
    let (w, h, auto, vertical) = {
        let s = app.state.borrow();
        let c = &s.project.canvas;
        (
            c.width,
            c.height,
            s.project.canvas_auto,
            s.project.is_vertical(),
        )
    };
    note(
        b,
        &format!("Now {w}×{h}, {:.2}:1.", w as f64 / h.max(1) as f64),
    );
    let short = gtk::Button::with_label(if vertical {
        "Back to widescreen"
    } else {
        "Make it a Short"
    });
    short.add_css_class("suggested-action");
    short.add_css_class("pill");
    short.set_tooltip_text(Some(
        "Vertical 9:16 for YouTube Shorts and phones, in one click",
    ));
    let a = app.clone();
    short.connect_clicked(move |_| {
        a.edit(|p| p.set_shape(if vertical { None } else { Some((2160, 3840)) }));
        if !vertical {
            a.toast("Vertical now. Use Left ← → right on a scene to choose what shows.");
        }
    });
    b.append(&short);
    if vertical {
        let blurred = app.state.borrow().project.video.clips.iter().any(|c| {
            matches!(
                c.fx.background.as_ref().map(|b| &b.what),
                Some(Behind::Itself)
            )
        });
        let s = gtk::Switch::new();
        s.set_active(blurred);
        s.set_valign(gtk::Align::Center);
        let a = app.clone();
        s.connect_active_notify(move |s| {
            let on = s.is_active();
            a.edit(|p| {
                for c in p.video.clips.iter_mut().filter(|c| !c.is_title()) {
                    let own = matches!(
                        c.fx.background.as_ref().map(|b| &b.what),
                        Some(Behind::Itself)
                    );
                    if on && c.fx.background.is_none() {
                        c.fx.background = Some(crate::fx::Background {
                            what: Behind::Itself,
                            blur: 60.0,
                        });
                        c.fx.fill = Some(false);
                    } else if !on && own {
                        c.fx.background = None;
                        c.fx.fill = None;
                    }
                }
            });
        });
        b.append(&super::inspector_labelled(
            "Show the whole picture over a blurred copy",
            &s,
        ));
    }
    b.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let row = |name: &str, on: bool, size: Option<(u32, u32)>| {
        let x = gtk::ToggleButton::with_label(name);
        x.set_active(on);
        if let Some(l) = x.child().and_downcast::<gtk::Label>() {
            l.set_xalign(0.0);
        }
        let a = app.clone();
        x.connect_clicked(move |_| {
            a.edit(|p| p.set_shape(size));
            rebuild(&a);
        });
        b.append(&x);
    };
    row("Same as my footage", auto, None);
    for (name, sw, sh) in crate::project::SHAPES {
        row(name, !auto && (*sw, *sh) == (w, h), Some((*sw, *sh)));
    }
    note(b, "Scenes fill the frame and what doesn't fit is cut off. Change that per scene with Fit, on the right.");
}

// -------------------------------------------------------------- assistant

fn assistant(app: &Rc<App>, b: &gtk::Box) {
    heading(b, "Assistant");
    let t = &app.tools;
    let exe = crate::engines::llama_server();
    let brain = t.brain.borrow().clone();
    if t.loading.get() {
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let s = gtk::Spinner::new();
        s.start();
        r.append(&s);
        r.append(&gtk::Label::new(Some("Loading the model…")));
        b.append(&r);
        return;
    }
    let Some(brain) = brain else {
        note(b, "Load a GGUF chat model and ask for ideas, or say what you want changed. It runs on this computer with Phosphor's llama.cpp; Phosphor doesn't need to be open. It only suggests: nothing changes until you press Apply.");
        let Some(exe) = exe else {
            note(b, crate::engines::NO_BRAIN);
            return;
        };
        if let Some(last) = app.state.borrow().settings.chat_model.clone() {
            if Path::new(&last).is_file() {
                let x = gtk::Button::with_label(&format!(
                    "Load {}",
                    crate::library::nice_name(Path::new(&last))
                ));
                x.add_css_class("suggested-action");
                let (a, exe) = (app.clone(), exe.clone());
                x.connect_clicked(move |_| load(&a, exe.clone(), PathBuf::from(&last)));
                b.append(&x);
            }
        }
        let x = gtk::Button::with_label("Choose a model (.gguf)…");
        let a = app.clone();
        x.connect_clicked(move |_| {
            let (a2, exe) = (a.clone(), exe.clone());
            dialogs::pick_file(
                &a,
                "Choose a GGUF chat model",
                "GGUF models",
                &["*.gguf"],
                move |p| load(&a2, exe.clone(), p),
            );
        });
        b.append(&x);
        return;
    };
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let l = gtk::Label::new(Some(&crate::library::nice_name(&brain.model)));
    l.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    l.set_hexpand(true);
    l.set_xalign(0.0);
    let e = gtk::Button::with_label("Eject");
    e.set_tooltip_text(Some("Unload the model and free the memory"));
    let a = app.clone();
    e.connect_clicked(move |_| {
        a.tools.brain.borrow_mut().take();
        rebuild(&a);
    });
    r.append(&l);
    r.append(&e);
    b.append(&r);
    if t.chat.borrow().is_empty() {
        note(b, "Try “make the opening feel like an old tape”, “slow down 3 to 5 seconds”, or “ideas for a title?”");
    }
    for (i, s) in t.chat.borrow().iter().enumerate() {
        let c = gtk::Box::new(gtk::Orientation::Vertical, 4);
        c.add_css_class("card");
        let who = gtk::Label::new(Some(if s.turn.user { "You" } else { "AI" }));
        who.add_css_class("caption-heading");
        who.set_xalign(0.0);
        let w = gtk::Label::new(Some(&s.turn.text));
        w.set_wrap(true);
        w.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        w.set_xalign(0.0);
        w.set_selectable(true);
        for x in [&who, &w] {
            x.set_margin_start(8);
            x.set_margin_end(8);
            c.append(x);
        }
        who.set_margin_top(6);
        w.set_margin_bottom(6);
        if !s.proposals.is_empty() {
            for p in &s.proposals {
                let l = gtk::Label::new(Some(&format!(
                    "• {}",
                    p.describe_for(&app.state.borrow().project)
                )));
                l.set_wrap(true);
                l.set_xalign(0.0);
                l.set_margin_start(8);
                l.set_margin_end(8);
                c.append(&l);
            }
            let x = gtk::Button::with_label(if s.applied { "Applied" } else { "Apply" });
            x.set_sensitive(!s.applied);
            x.add_css_class("suggested-action");
            x.set_margin_start(8);
            x.set_margin_end(8);
            x.set_margin_bottom(8);
            let a = app.clone();
            x.connect_clicked(move |_| apply(&a, i));
            c.append(&x);
        }
        if !s.note.is_empty() {
            let l = note(&c, &s.note);
            l.set_margin_start(8);
            l.set_margin_end(8);
            l.set_margin_bottom(6);
        }
        b.append(&c);
    }
    if t.thinking.get() {
        note(b, "Thinking…");
        return;
    }
    if brain.eyes {
        let c = gtk::CheckButton::with_label("Let it look at this frame");
        c.set_active(t.look.get());
        let a = app.clone();
        c.connect_toggled(move |c| a.tools.look.set(c.is_active()));
        b.append(&c);
    }
    let e = gtk::Entry::new();
    e.set_placeholder_text(Some("Ask, or say what to change"));
    e.set_text(&t.draft.borrow());
    let a = app.clone();
    e.connect_changed(move |e| *a.tools.draft.borrow_mut() = e.text().to_string());
    let a = app.clone();
    e.connect_activate(move |e| {
        let q = e.text().trim().to_string();
        if !q.is_empty() {
            a.tools.draft.borrow_mut().clear();
            ask(&a, q);
        }
    });
    // Focused once the panel is on screen (see `rebuild`); before that the
    // typing would land on the timeline's shortcuts.
    e.set_widget_name("ask");
    b.append(&e);
    note(
        b,
        "Models make mistakes. This one only knows your clip list and captions, not the footage.",
    );
}

fn load(app: &Rc<App>, exe: PathBuf, model: PathBuf) {
    app.tools.loading.set(true);
    rebuild(app);
    let a = app.clone();
    glib::spawn_future_local(async move {
        let m = model.clone();
        let r = gio::spawn_blocking(move || Brain::load(&exe, &m)).await;
        a.tools.loading.set(false);
        match r {
            Ok(Ok(b)) => {
                *a.tools.brain.borrow_mut() = Some(Arc::new(b));
                a.state.borrow_mut().settings.chat_model = Some(model.display().to_string());
            }
            Ok(Err(e)) => a.toast(&format!("Couldn't load it: {e}")),
            Err(_) => a.toast("Couldn't load the model"),
        }
        rebuild(&a);
    });
}

fn ask(app: &Rc<App>, q: String) {
    let Some(brain) = app.tools.brain.borrow().clone() else {
        return;
    };
    app.tools.chat.borrow_mut().push(Said {
        turn: Turn {
            user: true,
            text: q,
        },
        proposals: vec![],
        applied: false,
        note: String::new(),
    });
    app.tools.thinking.set(true);
    rebuild(app);
    let turns: Vec<Turn> = app
        .tools
        .chat
        .borrow()
        .iter()
        .map(|s| s.turn.clone())
        .collect();
    let (p, ph) = {
        let s = app.state.borrow();
        (s.project.clone(), s.playhead)
    };
    let look = brain.eyes && app.tools.look.get();
    let a = app.clone();
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(move || {
            let jpg = if look {
                match crate::timeline::frame_jpeg(&p, ph, 768) {
                    Ok(j) => Some(j),
                    Err(e) => return Err(format!("couldn't show it the frame: {e}")),
                }
            } else {
                None
            };
            brain.ask(&p, ph, &turns, jpg.as_deref())
        })
        .await;
        a.tools.thinking.set(false);
        let said = match r {
            Ok(Ok(x)) => Said {
                turn: Turn {
                    user: false,
                    text: if x.say.is_empty() && x.proposals.is_empty() {
                        "(it had nothing to say)".into()
                    } else {
                        x.say
                    },
                },
                proposals: x.proposals,
                applied: false,
                note: match x.dropped {
                    0 => String::new(),
                    1 => "One suggestion wasn't something Film can do, so it's left out.".into(),
                    n => {
                        format!("{n} suggestions weren't things Film can do, so they're left out.")
                    }
                },
            },
            Ok(Err(e)) => Said {
                turn: Turn {
                    user: false,
                    text: String::new(),
                },
                proposals: vec![],
                applied: false,
                note: format!("That didn't work: {e}"),
            },
            Err(_) => Said {
                turn: Turn {
                    user: false,
                    text: String::new(),
                },
                proposals: vec![],
                applied: false,
                note: "That didn't work.".into(),
            },
        };
        a.tools.chat.borrow_mut().push(said);
        rebuild(&a);
    });
}

/// Run what the person approved, as one step to undo.
fn apply(app: &Rc<App>, i: usize) {
    let cmds = match app.tools.chat.borrow().get(i) {
        Some(s) if !s.applied => s.proposals.clone(),
        _ => return,
    };
    let at = app.state.borrow().playhead;
    let (mut done, mut bad) = (0, Vec::new());
    app.edit(|p| {
        for c in &cmds {
            match crate::commands::apply(p, c, at) {
                Some(Ok(_)) => done += 1,
                Some(Err(e)) => bad.push(e),
                None => {}
            }
        }
    });
    if let Some(s) = app.tools.chat.borrow_mut().get_mut(i) {
        s.applied = true;
        if !bad.is_empty() {
            s.note = format!("{} didn't work: {}", bad.len(), bad.join("; "));
        }
    }
    app.toast(&match done {
        0 => "Nothing changed".to_string(),
        1 => "Done. Undo takes it back.".to_string(),
        n => format!("{n} changes made. One undo takes them all back."),
    });
    rebuild(app);
}
