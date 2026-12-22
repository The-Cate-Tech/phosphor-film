// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The window. Layout, top to bottom:
//!
//!   header bar   Open · Save · Import · [title] · Codecs · Export · menu
//!   viewer       the picture (GPU sink) | inspector for the selected clip
//!   transport    play · timecode · edit buttons · record narration · meter
//!   timeline     ruler, Video, Audio 1-4, Narration (live waveform)
//!
//! Every change to the project goes through `App::edit` (undo + rebuild) or
//! `App::run_command` (the same path the Phosphor socket uses).

pub mod capture_window;
pub mod dialogs;
pub mod inspector;
pub mod timeline_view;
pub use inspector::labelled as inspector_labelled;

use crate::commands::{Command, Reply};
use crate::edit::{self, Clipboard, Scope};
use crate::narration::Recorder;
use crate::project::{Clip, ClipKind, Project, TrackRef};
use crate::settings::Settings;
use crate::theme::{Look, Themer};
use crate::timeline::Engine;
use adw::prelude::*;
use gst::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

pub const APP_ID: &str = "io.github.the_cate_tech.PhosphorFilm";
const UNDO_LIMIT: usize = 60;

/// A time range picked with the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    pub a: f64,
    pub b: f64,
    pub scope: Scope,
}

impl Selection {
    pub fn lo(&self) -> f64 {
        self.a.min(self.b)
    }
    pub fn hi(&self) -> f64 {
        self.a.max(self.b)
    }
    pub fn len(&self) -> f64 {
        self.hi() - self.lo()
    }
}

pub struct State {
    pub project: Project,
    pub undo: Vec<Project>,
    pub redo: Vec<Project>,
    pub clipboard: Clipboard,
    pub selection: Option<Selection>,
    pub selected_clip: Option<u64>,
    pub playhead: f64,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub settings: Settings,
    /// Timeline zoom: pixels per second.
    pub pps: f64,
    /// Seconds at the left edge of the timeline.
    pub scroll: f64,
    /// Restrict edits to the lane they were made in.
    pub one_track: bool,
    /// While dragging an image's edge: (clip id, new length).
    pub stretch_preview: Option<(u64, f64)>,
    /// Green flash over just-inserted material.
    pub flash: Option<(f64, f64, Instant)>,
    pub recorder: Option<Recorder>,
    pub live_levels: Vec<f64>,
    /// Peaks per file for waveforms (100 per second).
    pub waveforms: HashMap<String, Rc<Vec<f32>>>,
    pub waveform_pending: std::collections::HashSet<String>,
    pub last_live_edit: Option<(String, Instant)>,
    pub hover: Option<(f64, f64)>,
    /// Viewer A/B: show footage as recorded (squeezed).
    pub squeezed_view: bool,
    /// Frame lines drawn over the viewer (width/height), if any.
    pub guide: Option<f64>,
}

pub struct Widgets {
    pub window: adw::ApplicationWindow,
    pub title: adw::WindowTitle,
    pub toasts: adw::ToastOverlay,
    pub picture: gtk::Picture,
    pub timeline: gtk::DrawingArea,
    pub hscroll: gtk::Adjustment,
    pub timecode: gtk::Label,
    pub play: gtk::Button,
    pub record: gtk::ToggleButton,
    pub meter: gtk::LevelBar,
    pub inspector: gtk::Box,
    pub one_track: gtk::ToggleButton,
    pub guides: gtk::DrawingArea,
}

pub struct App {
    pub state: RefCell<State>,
    pub engine: RefCell<Engine>,
    pub w: std::cell::OnceCell<Widgets>,
    pub themer: std::cell::OnceCell<Themer>,
    pub server: RefCell<Option<crate::commands::Server>>,
    pub requests: RefCell<Option<std::sync::mpsc::Receiver<crate::commands::Request>>>,
    pub rebuild_pending: Cell<Option<glib::SourceId>>,
    pub export_job: RefCell<Option<Engine>>,
}

pub fn run_with(open: Option<PathBuf>) -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let open = RefCell::new(open);
    app.connect_activate(move |a| {
        build(a, open.borrow_mut().take());
    });
    app.run_with_args::<&str>(&[])
}

fn build(gapp: &adw::Application, open: Option<PathBuf>) {
    let settings = Settings::load();
    let gpu_grade = settings
        .gpu_grade
        .unwrap_or_else(crate::gstplugin::gpu_grade_works);
    crate::codecs::set_gpu_decode(settings.gpu_decode);
    let engine = match Engine::new(gpu_grade) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("phosphor-film: can't start the editing engine: {e}");
            return;
        }
    };
    let app = Rc::new(App {
        state: RefCell::new(State {
            project: Project::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            clipboard: Clipboard::default(),
            selection: None,
            selected_clip: None,
            playhead: 0.0,
            path: None,
            dirty: false,
            settings,
            pps: 40.0,
            scroll: 0.0,
            one_track: false,
            stretch_preview: None,
            flash: None,
            recorder: None,
            live_levels: Vec::new(),
            waveforms: HashMap::new(),
            waveform_pending: Default::default(),
            last_live_edit: None,
            hover: None,
            squeezed_view: false,
            guide: None,
        }),
        engine: RefCell::new(engine),
        w: Default::default(),
        themer: Default::default(),
        server: RefCell::new(None),
        requests: RefCell::new(None),
        rebuild_pending: Cell::new(None),
        export_job: RefCell::new(None),
    });

    let themer = Themer::install();
    themer.apply(Look::from_id(&app.state.borrow().settings.look));
    let _ = app.themer.set(themer);

    let window = adw::ApplicationWindow::builder()
        .application(gapp)
        .default_width(1440)
        .default_height(920)
        .title("Phosphor Film")
        .icon_name(APP_ID)
        .build();

    // ---- header
    let header = adw::HeaderBar::new();
    let title = adw::WindowTitle::new("Phosphor Film", "Untitled film");
    header.set_title_widget(Some(&title));
    let btn = |icon: &str, tip: &str| {
        let b = gtk::Button::from_icon_name(icon);
        b.set_tooltip_text(Some(tip));
        b
    };
    let open_b = btn("document-open-symbolic", "Open project (Ctrl+O)");
    let save_b = btn("document-save-symbolic", "Save project (Ctrl+S)");
    let import_b = gtk::Button::with_label("Add media");
    import_b.add_css_class("suggested-action");
    import_b.set_tooltip_text(Some(
        "Add videos, sound or pictures to the timeline (Ctrl+I)",
    ));
    let export_b = gtk::Button::with_label("Export");
    export_b.add_css_class("suggested-action");
    export_b.set_tooltip_text(Some("Make a file for Blu-ray or Jellyfin (Ctrl+E)"));
    let codecs_b = btn("applications-multimedia-symbolic", "Codecs and GPU");
    let menu = gio::Menu::new();
    menu.append(Some("New project"), Some("app.new"));
    menu.append(Some("Save as…"), Some("app.save-as"));
    menu.append(Some("Add title card"), Some("app.add-title"));
    menu.append(Some("Add credits"), Some("app.add-credits"));
    menu.append(Some("Sync all audio to camera sound"), Some("app.sync-all"));
    menu.append(Some("Preferences"), Some("app.preferences"));
    menu.append(Some("Keyboard shortcuts"), Some("app.shortcuts"));
    menu.append(Some("About Phosphor Film"), Some("app.about"));
    let menu_b = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&menu)
        .tooltip_text("Menu")
        .build();
    header.pack_start(&open_b);
    header.pack_start(&save_b);
    header.pack_start(&import_b);
    header.pack_end(&menu_b);
    header.pack_end(&export_b);
    header.pack_end(&codecs_b);

    // ---- viewer + inspector
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Contain);
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    picture.add_css_class("phosphor-viewer");
    // Frame lines drawn over the picture (doesn't take clicks).
    let guides = gtk::DrawingArea::new();
    guides.set_can_target(false);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&picture));
    overlay.add_overlay(&guides);
    overlay.set_vexpand(true);
    let squeezed_b = gtk::ToggleButton::with_label("As recorded");
    squeezed_b.set_tooltip_text(Some(
        "Show the footage squeezed, the way the camera recorded it. Off = desqueezed (what you'll export).",
    ));
    let mut guide_items: Vec<&str> = vec!["No frame lines"];
    let guide_values: Vec<Option<f64>> = std::iter::once(None)
        .chain(
            crate::desqueeze::DELIVERY_ASPECTS
                .iter()
                .map(|(_, a)| Some(*a)),
        )
        .chain(std::iter::once(Some(4.0 / 3.0)))
        .collect();
    guide_items.extend(crate::desqueeze::DELIVERY_ASPECTS.iter().map(|(n, _)| *n));
    guide_items.push("4:3");
    let guide_dd = gtk::DropDown::from_strings(&guide_items);
    guide_dd.set_tooltip_text(Some("Frame lines: see where a delivery crop would fall"));
    let viewer_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    viewer_bar.set_margin_start(8);
    viewer_bar.set_margin_end(8);
    viewer_bar.set_margin_top(4);
    viewer_bar.set_margin_bottom(4);
    let vb_spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    vb_spacer.set_hexpand(true);
    let capture_b = gtk::Button::with_label("Record from capture card");
    capture_b.set_tooltip_text(Some(
        "Record video and sound from an HDMI capture card, desqueezed live",
    ));
    viewer_bar.append(&squeezed_b);
    viewer_bar.append(&guide_dd);
    viewer_bar.append(&vb_spacer);
    viewer_bar.append(&capture_b);
    let viewer_frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
    viewer_frame.append(&overlay);
    viewer_frame.append(&viewer_bar);
    let inspector = gtk::Box::new(gtk::Orientation::Vertical, 12);
    inspector.set_margin_top(12);
    inspector.set_margin_bottom(12);
    inspector.set_margin_start(12);
    inspector.set_margin_end(12);
    let insp_scroll = gtk::ScrolledWindow::builder()
        .child(&inspector)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .width_request(360)
        .build();
    let top = gtk::Paned::new(gtk::Orientation::Horizontal);
    top.set_start_child(Some(&viewer_frame));
    top.set_end_child(Some(&insp_scroll));
    top.set_resize_end_child(false);
    top.set_shrink_end_child(false);

    // ---- transport
    let play = btn("media-playback-start-symbolic", "Play / pause (Space)");
    let timecode = gtk::Label::new(Some("00:00:00:00"));
    timecode.add_css_class("phosphor-readout");
    timecode.set_width_chars(12);
    let cut_b = btn("edit-cut-symbolic", "Cut the selected range (Ctrl+X)");
    let copy_b = btn("edit-copy-symbolic", "Copy the selected range (Ctrl+C)");
    let paste_b = btn("edit-paste-symbolic", "Paste at the playhead (Ctrl+V)");
    let delete_b = btn(
        "edit-delete-symbolic",
        "Delete the selected range and close the gap (Delete)",
    );
    let split_b = btn("edit-select-all-symbolic", "Split at the playhead (S)");
    split_b.set_icon_name("object-flip-horizontal-symbolic");
    let undo_b = btn("edit-undo-symbolic", "Undo (Ctrl+Z)");
    let redo_b = btn("edit-redo-symbolic", "Redo (Ctrl+Shift+Z)");
    let one_track = gtk::ToggleButton::with_label("Only this track");
    one_track.set_tooltip_text(Some(
        "Off: cuts and deletes act on every track, so sound stays in sync (recommended).\n\
         On: only the track you selected; a gap is left instead.",
    ));
    let record = gtk::ToggleButton::builder()
        .icon_name("media-record-symbolic")
        .tooltip_text("Record narration over the film as it plays (use headphones)")
        .build();
    record.add_css_class("destructive-action");
    let meter = gtk::LevelBar::for_interval(0.0, 1.0);
    meter.set_width_request(120);
    meter.set_valign(gtk::Align::Center);
    meter.add_css_class("phosphor-meter");
    let zoom_out = btn("zoom-out-symbolic", "Zoom out (Ctrl+scroll)");
    let zoom_in = btn("zoom-in-symbolic", "Zoom in (Ctrl+scroll)");
    let transport = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    transport.set_margin_start(8);
    transport.set_margin_end(8);
    transport.set_margin_top(4);
    transport.set_margin_bottom(4);
    for wdg in [play.upcast_ref::<gtk::Widget>(), timecode.upcast_ref()] {
        transport.append(wdg);
    }
    let sep = || gtk::Separator::new(gtk::Orientation::Vertical);
    transport.append(&sep());
    for b in [
        &cut_b, &copy_b, &paste_b, &delete_b, &split_b, &undo_b, &redo_b,
    ] {
        b.add_css_class("flat");
        transport.append(b);
    }
    transport.append(&one_track);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    transport.append(&spacer);
    let rec_label = gtk::Label::new(Some("Narration"));
    rec_label.add_css_class("dim-label");
    transport.append(&rec_label);
    transport.append(&record);
    transport.append(&meter);
    transport.append(&sep());
    zoom_out.add_css_class("flat");
    zoom_in.add_css_class("flat");
    transport.append(&zoom_out);
    transport.append(&zoom_in);

    // ---- timeline
    let timeline = gtk::DrawingArea::new();
    timeline.set_vexpand(true);
    timeline.set_hexpand(true);
    timeline.set_content_height(timeline_view::total_height() as i32);
    timeline.set_focusable(true);
    let hscroll = gtk::Adjustment::new(0.0, 0.0, 60.0, 1.0, 10.0, 30.0);
    let scrollbar = gtk::Scrollbar::new(gtk::Orientation::Horizontal, Some(&hscroll));
    let bottom = gtk::Box::new(gtk::Orientation::Vertical, 0);
    bottom.append(&transport);
    bottom.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    bottom.append(&timeline);
    bottom.append(&scrollbar);

    let main = gtk::Paned::new(gtk::Orientation::Vertical);
    main.set_start_child(Some(&top));
    main.set_end_child(Some(&bottom));
    main.set_position(520);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&main));
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(&toasts));
    window.set_content(Some(&tv));

    let _ = app.w.set(Widgets {
        window: window.clone(),
        title,
        toasts,
        picture,
        timeline: timeline.clone(),
        hscroll: hscroll.clone(),
        timecode,
        play: play.clone(),
        record: record.clone(),
        meter,
        inspector,
        one_track: one_track.clone(),
        guides: guides.clone(),
    });

    setup_sink(&app);
    {
        let a = app.clone();
        guides.set_draw_func(move |area, cr, w, h| draw_guides(&a, area, cr, w as f64, h as f64));
        let a = app.clone();
        squeezed_b.connect_toggled(move |b| {
            a.state.borrow_mut().squeezed_view = b.is_active();
            a.rebuild_now();
        });
        let a = app.clone();
        guide_dd.connect_selected_notify(move |d| {
            a.state.borrow_mut().guide = guide_values.get(d.selected() as usize).copied().flatten();
            a.w().guides.queue_draw();
        });
        let a = app.clone();
        capture_b.connect_clicked(move |_| capture_window::open(&a));
    }
    timeline_view::attach(&app);
    install_actions(&app, gapp);

    // ---- buttons
    let a = app.clone();
    play.connect_clicked(move |_| a.toggle_play());
    let a = app.clone();
    open_b.connect_clicked(move |_| dialogs::open_project(&a));
    let a = app.clone();
    save_b.connect_clicked(move |_| a.save(false));
    let a = app.clone();
    import_b.connect_clicked(move |_| {
        let at = a.state.borrow().project.video.end();
        dialogs::pick_media(&a, TrackRef::Video, at)
    });
    let a = app.clone();
    export_b.connect_clicked(move |_| dialogs::export(&a));
    let a = app.clone();
    codecs_b.connect_clicked(move |_| dialogs::codecs(&a));
    let a = app.clone();
    cut_b.connect_clicked(move |_| a.range_op(RangeOp::Cut));
    let a = app.clone();
    copy_b.connect_clicked(move |_| a.range_op(RangeOp::Copy));
    let a = app.clone();
    delete_b.connect_clicked(move |_| a.range_op(RangeOp::Delete));
    let a = app.clone();
    paste_b.connect_clicked(move |_| a.paste_at_playhead());
    let a = app.clone();
    split_b.connect_clicked(move |_| a.split_at_playhead());
    let a = app.clone();
    undo_b.connect_clicked(move |_| a.undo());
    let a = app.clone();
    redo_b.connect_clicked(move |_| a.redo());
    let a = app.clone();
    one_track.connect_toggled(move |b| a.state.borrow_mut().one_track = b.is_active());
    let a = app.clone();
    record.connect_toggled(move |b| a.set_recording(b.is_active()));
    let a = app.clone();
    zoom_in.connect_clicked(move |_| a.zoom(1.5, None));
    let a = app.clone();
    zoom_out.connect_clicked(move |_| a.zoom(1.0 / 1.5, None));
    let a = app.clone();
    hscroll.connect_value_changed(move |adj| {
        if let Ok(mut s) = a.state.try_borrow_mut() {
            s.scroll = adj.value();
        }
        a.w().timeline.queue_draw();
    });

    // ---- ticks: playhead, levels, commands
    let a = app.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(33), move || {
        a.tick();
        glib::ControlFlow::Continue
    });
    let a = app.clone();
    if let Some(bus) = app.engine.borrow().pipeline.bus() {
        let _watch = bus.add_watch_local(move |_, msg| {
            if let gst::MessageView::Error(e) = msg.view() {
                a.toast(&format!("Playback problem: {}", e.error()));
                eprintln!("phosphor-film: {:?}", e.debug());
            }
            glib::ControlFlow::Continue
        });
        // Keep the watch alive for the window's lifetime.
        unsafe { window.set_data("bus-watch", _watch) };
    }

    if app.state.borrow().settings.allow_control {
        app.set_control(true);
    }

    window.connect_close_request(glib::clone!(
        #[strong]
        app,
        move |_| {
            app.engine.borrow().stop();
            app.state.borrow().settings.save();
            glib::Propagation::Proceed
        }
    ));

    app.rebuild_now();
    app.refresh_all();
    window.present();

    if let Some(p) = open {
        if p.extension().and_then(|e| e.to_str()) == Some("pfilm") {
            app.open(&p);
        } else {
            app.import(vec![p], TrackRef::Video, 0.0);
        }
    }
    if !app.state.borrow().settings.seen_codec_notice {
        let missing = crate::codecs::check()
            .iter()
            .any(|s| s.need.essential && !s.satisfied());
        if missing {
            dialogs::codecs(&app);
        }
        app.state.borrow_mut().settings.seen_codec_notice = true;
    }
}

/// Frame lines over the viewer: where a delivery crop would fall inside
/// the picture currently shown (squeezed or desqueezed).
fn draw_guides(app: &Rc<App>, _area: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: f64, h: f64) {
    let (guide, view_aspect) = {
        let s = app.state.borrow();
        let p = if s.squeezed_view {
            crate::anamorphic::squeezed_view(&s.project)
        } else {
            s.project.clone()
        };
        (
            s.guide,
            p.canvas.width as f64 / p.canvas.height.max(1) as f64,
        )
    };
    let Some(g) = guide else { return };
    // The picture is drawn "contain": find its rectangle.
    let (pw, ph) = if w / h > view_aspect {
        (h * view_aspect, h)
    } else {
        (w, w / view_aspect)
    };
    let (px, py) = ((w - pw) / 2.0, (h - ph) / 2.0);
    let (gw, gh) = if g > view_aspect {
        (pw, pw / g)
    } else {
        (ph * g, ph)
    };
    let (gx, gy) = (px + (pw - gw) / 2.0, py + (ph - gh) / 2.0);
    let p = crate::theme::paint::PHOSPHOR;
    // Dim what falls outside the frame, then draw the lines.
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.45);
    cr.rectangle(px, py, pw, gy - py);
    cr.rectangle(px, gy + gh, pw, py + ph - gy - gh);
    cr.rectangle(px, gy, gx - px, gh);
    cr.rectangle(gx + gw, gy, px + pw - gx - gw, gh);
    let _ = cr.fill();
    cr.set_source_rgba(p.0, p.1, p.2, 0.9);
    cr.set_line_width(1.5);
    cr.rectangle(gx + 0.75, gy + 0.75, gw - 1.5, gh - 1.5);
    let _ = cr.stroke();
    cr.select_font_face(
        "Inter",
        gtk::cairo::FontSlant::Normal,
        gtk::cairo::FontWeight::Bold,
    );
    cr.set_font_size(12.0);
    cr.move_to(gx + 8.0, gy + 18.0);
    let _ = cr.show_text(&format!("{g:.2}:1"));
}

/// GPU video sink: gtk4paintablesink (inside glsinkbin when GTK has GL).
fn setup_sink(app: &Rc<App>) {
    let Ok(sink) = gst::ElementFactory::make("gtk4paintablesink").build() else {
        app.toast("The preview sink (gtk4paintablesink) is missing; playback is sound-only.");
        return;
    };
    let paintable = sink.property::<gdk::Paintable>("paintable");
    let has_gl = paintable
        .property::<Option<gdk::GLContext>>("gl-context")
        .is_some();
    let video_sink = if has_gl {
        gst::ElementFactory::make("glsinkbin")
            .property("sink", &sink)
            .build()
            .unwrap_or(sink)
    } else {
        sink
    };
    app.w().picture.set_paintable(Some(&paintable));
    app.engine
        .borrow()
        .pipeline
        .set_property("video-sink", &video_sink);
}

fn install_actions(app: &Rc<App>, gapp: &adw::Application) {
    let add = |name: &str, accels: &[&str], f: Box<dyn Fn()>| {
        let act = gio::SimpleAction::new(name, None);
        act.connect_activate(move |_, _| f());
        gapp.add_action(&act);
        if !accels.is_empty() {
            gapp.set_accels_for_action(&format!("app.{name}"), accels);
        }
    };
    macro_rules! act {
        ($name:expr, $accels:expr, $body:expr) => {{
            let a = app.clone();
            add($name, $accels, Box::new(move || ($body)(&a)));
        }};
    }
    act!("play", &["space"], |a: &Rc<App>| a.toggle_play());
    act!("cut", &["<Ctrl>x"], |a: &Rc<App>| a.range_op(RangeOp::Cut));
    act!("copy", &["<Ctrl>c"], |a: &Rc<App>| a
        .range_op(RangeOp::Copy));
    act!("paste", &["<Ctrl>v"], |a: &Rc<App>| a.paste_at_playhead());
    act!("delete", &["Delete", "BackSpace"], |a: &Rc<App>| a
        .delete_key());
    act!("split", &["s"], |a: &Rc<App>| a.split_at_playhead());
    act!("undo", &["<Ctrl>z"], |a: &Rc<App>| a.undo());
    act!("redo", &["<Ctrl><Shift>z", "<Ctrl>y"], |a: &Rc<App>| a
        .redo());
    act!("save", &["<Ctrl>s"], |a: &Rc<App>| a.save(false));
    act!("save-as", &["<Ctrl><Shift>s"], |a: &Rc<App>| a.save(true));
    act!("open", &["<Ctrl>o"], |a: &Rc<App>| dialogs::open_project(a));
    act!("new", &["<Ctrl>n"], |a: &Rc<App>| a.new_project());
    act!("import", &["<Ctrl>i"], |a: &Rc<App>| {
        let at = a.state.borrow().project.video.end();
        dialogs::pick_media(a, TrackRef::Video, at)
    });
    act!("export", &["<Ctrl>e"], |a: &Rc<App>| dialogs::export(a));
    act!("add-title", &["<Ctrl>t"], |a: &Rc<App>| {
        let at = a.state.borrow().playhead;
        a.add_title(crate::titles::TitleSpec::default(), at, 5.0);
    });
    act!("add-credits", &[], |a: &Rc<App>| {
        let at = a.state.borrow().project.video.end();
        a.add_title(
            crate::titles::TitleSpec::credits("Directed by\nYour Name\n\nMade with\nPhosphor Film"),
            at,
            12.0,
        );
    });
    act!("sync-all", &[], |a: &Rc<App>| a.sync_all());
    act!("preferences", &["<Ctrl>comma"], |a: &Rc<App>| {
        dialogs::preferences(a)
    });
    act!("shortcuts", &["<Ctrl>question"], |a: &Rc<App>| {
        dialogs::shortcuts(a)
    });
    act!("about", &[], |a: &Rc<App>| dialogs::about(a));
    act!("home", &["Home"], |a: &Rc<App>| a.seek(0.0, true));
    act!("end", &["End"], |a: &Rc<App>| {
        let d = a.state.borrow().project.duration();
        a.seek(d, true)
    });
    act!("left", &["Left"], |a: &Rc<App>| a.step(-1));
    act!("right", &["Right"], |a: &Rc<App>| a.step(1));
}

#[derive(Clone, Copy)]
pub enum RangeOp {
    Cut,
    Copy,
    Delete,
}

impl App {
    pub fn w(&self) -> &Widgets {
        self.w.get().expect("widgets built")
    }

    pub fn toast(&self, msg: &str) {
        if let Some(w) = self.w.get() {
            let t = adw::Toast::new(msg);
            t.set_timeout(5);
            w.toasts.add_toast(t);
        } else {
            eprintln!("{msg}");
        }
    }

    // ------------------------------------------------------------ editing

    /// Run an edit with undo, then rebuild the preview.
    pub fn edit<R>(self: &Rc<Self>, f: impl FnOnce(&mut Project) -> R) -> R {
        let r = {
            let mut s = self.state.borrow_mut();
            let snapshot = s.project.clone();
            s.undo.push(snapshot);
            if s.undo.len() > UNDO_LIMIT {
                s.undo.remove(0);
            }
            s.redo.clear();
            s.dirty = true;
            s.last_live_edit = None;
            f(&mut s.project)
        };
        self.follow_canvas();
        self.after_edit();
        r
    }

    /// Keep the film's shape on the first clip (after desqueeze) and say so.
    fn follow_canvas(self: &Rc<Self>) {
        let changed = crate::anamorphic::follow_canvas(&mut self.state.borrow_mut().project);
        if let Some((w, h)) = changed {
            self.toast(&format!(
                "The film is now {w}×{h} ({:.2}:1) to match your first clip",
                w as f64 / h as f64
            ));
        }
    }

    /// Slider-style edit: one undo step per gesture (same key within 1.5 s).
    pub fn edit_live(self: &Rc<Self>, key: &str, rebuild: bool, f: impl FnOnce(&mut Project)) {
        {
            let mut s = self.state.borrow_mut();
            let fresh = match &s.last_live_edit {
                Some((k, t)) => k != key || t.elapsed().as_secs_f64() > 1.5,
                None => true,
            };
            if fresh {
                let snap = s.project.clone();
                s.undo.push(snap);
                s.redo.clear();
            }
            s.last_live_edit = Some((key.to_string(), Instant::now()));
            s.dirty = true;
            f(&mut s.project);
        }
        if crate::anamorphic::follow_canvas(&mut self.state.borrow_mut().project).is_some() {
            self.schedule_rebuild();
        }
        if rebuild {
            self.schedule_rebuild();
        }
        self.w().timeline.queue_draw();
        self.update_title();
    }

    fn after_edit(self: &Rc<Self>) {
        {
            let mut s = self.state.borrow_mut();
            if let Some(id) = s.selected_clip {
                if s.project.find(id).is_none() {
                    s.selected_clip = None;
                }
            }
        }
        self.rebuild_now();
        self.refresh_all();
    }

    pub fn undo(self: &Rc<Self>) {
        let ok = {
            let mut s = self.state.borrow_mut();
            match s.undo.pop() {
                Some(prev) => {
                    let cur = std::mem::replace(&mut s.project, prev);
                    s.redo.push(cur);
                    s.dirty = true;
                    true
                }
                None => false,
            }
        };
        if ok {
            self.after_edit();
        } else {
            self.toast("Nothing to undo");
        }
    }

    pub fn redo(self: &Rc<Self>) {
        let ok = {
            let mut s = self.state.borrow_mut();
            match s.redo.pop() {
                Some(next) => {
                    let cur = std::mem::replace(&mut s.project, next);
                    s.undo.push(cur);
                    true
                }
                None => false,
            }
        };
        if ok {
            self.after_edit();
        }
    }

    pub fn scope_for(&self, lane: Option<TrackRef>) -> Scope {
        match (self.state.borrow().one_track, lane) {
            (true, Some(t)) => Scope::One(t),
            _ => Scope::All,
        }
    }

    pub fn range_op(self: &Rc<Self>, op: RangeOp) {
        let sel = self.state.borrow().selection;
        let Some(sel) = sel else {
            self.toast("Drag across the timeline first to choose a range");
            return;
        };
        if sel.len() < crate::project::MIN_LEN {
            return;
        }
        match op {
            RangeOp::Copy => {
                let cb =
                    edit::copy_range(&self.state.borrow().project, sel.lo(), sel.hi(), sel.scope);
                self.state.borrow_mut().clipboard = cb;
                self.toast(&format!("Copied {:.1} s", sel.len()));
            }
            RangeOp::Cut | RangeOp::Delete => {
                let cb = self.edit(|p| edit::delete_range(p, sel.lo(), sel.hi(), sel.scope));
                let mut s = self.state.borrow_mut();
                if matches!(op, RangeOp::Cut) {
                    s.clipboard = cb;
                }
                s.selection = None;
                s.playhead = sel.lo();
                drop(s);
                self.seek(sel.lo(), true);
            }
        }
        self.w().timeline.queue_draw();
    }

    pub fn delete_key(self: &Rc<Self>) {
        if self.state.borrow().selection.is_some() {
            self.range_op(RangeOp::Delete);
        } else if let Some(id) = self.state.borrow().selected_clip {
            let ripple = !self.state.borrow().one_track;
            let _ = self.edit(|p| edit::remove_clip(p, id, ripple));
        }
    }

    pub fn paste_at_playhead(self: &Rc<Self>) {
        let (cb, at) = {
            let s = self.state.borrow();
            (s.clipboard.clone(), s.playhead)
        };
        if cb.is_empty() {
            self.toast("The clipboard is empty: select a range and Cut or Copy first");
            return;
        }
        self.edit(|p| edit::paste(p, &cb, at));
        self.state.borrow_mut().flash = Some((at, at + cb.length, Instant::now()));
    }

    pub fn split_at_playhead(self: &Rc<Self>) {
        let t = self.state.borrow().playhead;
        let scope = self.scope_for(None);
        self.edit(|p| edit::split_at(p, t, scope));
    }

    pub fn new_project(self: &Rc<Self>) {
        {
            let mut s = self.state.borrow_mut();
            s.project = Project::default();
            s.undo.clear();
            s.redo.clear();
            s.path = None;
            s.dirty = false;
            s.selection = None;
            s.selected_clip = None;
            s.playhead = 0.0;
        }
        self.rebuild_now();
        self.refresh_all();
    }

    // ------------------------------------------------------------ media

    /// Probe files off the main thread, then add them at `at`.
    pub fn import(self: &Rc<Self>, paths: Vec<PathBuf>, lane: TrackRef, at: f64) {
        let app = self.clone();
        glib::spawn_future_local(async move {
            let mut at = at;
            let mut batch_answer: Option<crate::desqueeze::Desqueeze> = None;
            for path in paths {
                let p2 = path.clone();
                let info = gio::spawn_blocking(move || crate::media::probe(&p2)).await;
                let info = match info {
                    Ok(Ok(i)) => i,
                    Ok(Err(e)) => {
                        app.toast(&format!("Couldn't add {}: {e}", path.display()));
                        continue;
                    }
                    Err(_) => continue,
                };
                let Some(clip) = clip_from_info(&path, &info) else {
                    app.toast(&format!(
                        "{} has no picture or sound Film can use",
                        path.display()
                    ));
                    continue;
                };
                // Sound-only files go to the lane they were dropped on (or A1);
                // anything with a picture goes on the Video track.
                let track = if matches!(
                    clip.kind,
                    ClipKind::Media {
                        has_video: false,
                        ..
                    }
                ) {
                    if matches!(lane, TrackRef::Audio(_) | TrackRef::Narration) {
                        lane
                    } else {
                        TrackRef::Audio(0)
                    }
                } else {
                    TrackRef::Video
                };
                for n in &info.notes {
                    app.toast(n);
                }
                let mut clip = clip;
                let len = clip.duration;
                let is_video = info.video.is_some() && !info.is_image;
                // Anamorphic: the file's own tag, then the project lens, then ask.
                if is_video {
                    let (w, h) = info
                        .video
                        .as_ref()
                        .map(|v| (v.width, v.height))
                        .unwrap_or((0, 0));
                    let decision = {
                        let s = app.state.borrow();
                        crate::anamorphic::decide(
                            info.lens_tag.clone(),
                            s.project.lens.as_ref(),
                            w,
                            h,
                        )
                    };
                    match decision {
                        crate::anamorphic::ImportLens::FromFile(d) => {
                            app.toast("Lens found in the file: desqueezed automatically");
                            clip.desqueeze = d;
                        }
                        crate::anamorphic::ImportLens::Project(d) => clip.desqueeze = d,
                        crate::anamorphic::ImportLens::Ask => {
                            if let Some(d) = batch_answer.clone() {
                                clip.desqueeze = d;
                            } else if let Some((d, for_all)) =
                                dialogs::ask_lens(&app, &clip.name(), w, h).await
                            {
                                if for_all {
                                    app.state.borrow_mut().project.lens = if d.factor > 1.0 {
                                        Some(d.clone())
                                    } else {
                                        None
                                    };
                                }
                                batch_answer = Some(d.clone());
                                clip.desqueeze = d;
                            }
                        }
                        crate::anamorphic::ImportLens::None => {}
                    }
                }
                let id = app.edit(|p| {
                    // Frame rate from the first video clip; the film's shape
                    // follows that clip after desqueeze (anamorphic::follow_canvas).
                    let first = !p.video.clips.iter().any(|c| {
                        matches!(
                            c.kind,
                            ClipKind::Media {
                                has_video: true,
                                ..
                            }
                        )
                    });
                    if is_video && first && p.canvas_auto {
                        if let Some(v) = &info.video {
                            let fps = if v.fps > 0.0 { v.fps } else { 24.0 };
                            let (num, den) = fps_fraction(fps);
                            p.canvas.fps_num = num;
                            p.canvas.fps_den = den;
                        }
                    }
                    edit::add_clip(p, track, clip, at)
                });
                let start = app
                    .state
                    .borrow()
                    .project
                    .find(id)
                    .map(|(_, c)| c.start)
                    .unwrap_or(at);
                app.state.borrow_mut().flash = Some((start, start + len, Instant::now()));
                app.state.borrow_mut().selected_clip = Some(id);
                at = start + len;
                app.refresh_all();
            }
        });
    }

    pub fn add_title(self: &Rc<Self>, spec: crate::titles::TitleSpec, at: f64, secs: f64) -> u64 {
        let clip = Clip {
            id: 0,
            kind: ClipKind::Title(spec),
            start: at,
            inpoint: 0.0,
            duration: secs,
            grade: Default::default(),
            desqueeze: Default::default(),
            volume: 1.0,
            muted: false,
            fx: Default::default(),
        };
        let id = self.edit(|p| edit::add_clip(p, TrackRef::Video, clip, at));
        self.state.borrow_mut().selected_clip = Some(id);
        self.refresh_all();
        id
    }

    /// Waveform peaks for a file, computed once in the background.
    pub fn waveform(self: &Rc<Self>, path: &str) -> Option<Rc<Vec<f32>>> {
        if let Some(w) = self.state.borrow().waveforms.get(path) {
            return Some(w.clone());
        }
        if !self
            .state
            .borrow_mut()
            .waveform_pending
            .insert(path.to_string())
        {
            return None;
        }
        let app = self.clone();
        let p = path.to_string();
        glib::spawn_future_local(async move {
            let uri = crate::media::to_uri(Path::new(&p));
            let peaks = gio::spawn_blocking(move || {
                let s = crate::audiosync::decode_mono(&uri, 1800.0).unwrap_or_default();
                let step = (crate::audiosync::ANALYSIS_RATE / 100) as usize;
                s.chunks(step)
                    .map(|c| c.iter().fold(0f32, |m, v| m.max(v.abs())))
                    .collect::<Vec<f32>>()
            })
            .await
            .unwrap_or_default();
            app.state.borrow_mut().waveforms.insert(p, Rc::new(peaks));
            app.w().timeline.queue_draw();
        });
        None
    }

    // ------------------------------------------------------------ audio sync

    /// Line `other` up with the camera clip it overlaps most.
    pub fn sync_clip(self: &Rc<Self>, other: u64, confirm_low: bool) {
        let (refc, oth) = {
            let s = self.state.borrow();
            let Some((_, o)) = s.project.find(other) else {
                return;
            };
            let o = o.clone();
            let r = best_reference(&s.project, &o);
            (r, o)
        };
        let Some(refc) = refc else {
            self.toast("Put the camera clip (with its own sound) on the Video track first");
            return;
        };
        let (Some(rp), Some(op)) = (media_path(&refc), media_path(&oth)) else {
            return;
        };
        self.toast("Listening for the clap…");
        let app = self.clone();
        glib::spawn_future_local(async move {
            let res =
                gio::spawn_blocking(move || -> Result<crate::audiosync::SyncResult, String> {
                    let a = crate::audiosync::decode_mono(
                        &crate::media::to_uri(Path::new(&rp)),
                        crate::audiosync::ANALYSIS_SECONDS,
                    )?;
                    let b = crate::audiosync::decode_mono(
                        &crate::media::to_uri(Path::new(&op)),
                        crate::audiosync::ANALYSIS_SECONDS,
                    )?;
                    crate::audiosync::find_offset(&a, &b, crate::audiosync::ANALYSIS_RATE, 120.0)
                        .ok_or_else(|| "no clear sound in one of the clips".to_string())
                })
                .await;
            match res {
                Ok(Ok(r)) => {
                    let new_start = refc.start + r.offset_s - refc.inpoint + oth.inpoint;
                    let apply = {
                        let app = app.clone();
                        move || match app.edit(|p| edit::move_clip(p, oth.id, new_start)) {
                            Ok(()) => app.toast(&format!(
                                "Synced \u{201c}{}\u{201d} ({:+.3} s, {:.0}% sure)",
                                oth.name(),
                                r.offset_s,
                                r.confidence * 100.0
                            )),
                            Err(e) => app.toast(&e),
                        }
                    };
                    if r.confidence >= crate::audiosync::CONFIDENT || !confirm_low {
                        apply();
                    } else {
                        dialogs::confirm(
                            &app,
                            "Not sure about this sync",
                            &format!(
                                "Film found a match {:+.3} s away but is only {:.0}% sure. \
                                 A clear clap or slate at the start of both recordings helps.",
                                r.offset_s,
                                r.confidence * 100.0
                            ),
                            "Move anyway",
                            Box::new(apply),
                        );
                    }
                }
                Ok(Err(e)) => app.toast(&format!("Couldn't sync: {e}")),
                Err(_) => app.toast("Couldn't sync"),
            }
        });
    }

    pub fn sync_all(self: &Rc<Self>) {
        let ids: Vec<u64> = {
            let s = self.state.borrow();
            s.project
                .audio
                .iter()
                .flat_map(|t| t.clips.iter().map(|c| c.id))
                .collect()
        };
        if ids.is_empty() {
            self.toast("Add a separate sound recording to Audio 1-4 first");
        }
        for id in ids {
            self.sync_clip(id, false);
        }
    }

    // ------------------------------------------------------------ playback

    /// The project as the viewer should show it (squeezed A/B view or not).
    fn view_project(&self) -> Project {
        let s = self.state.borrow();
        if s.squeezed_view {
            crate::anamorphic::squeezed_view(&s.project)
        } else {
            s.project.clone()
        }
    }

    fn preview_size_for(&self, p: &Project) -> (u32, u32) {
        let s = self.state.borrow();
        let c = &p.canvas;
        let h = s.settings.preview_height.min(c.height).max(144);
        let w = ((c.width as f64 * h as f64 / c.height as f64) / 2.0).round() as u32 * 2;
        (w.max(2), h - h % 2)
    }

    pub fn rebuild_now(self: &Rc<Self>) {
        if let Some(id) = self.rebuild_pending.take() {
            id.remove();
        }
        let project = self.view_project();
        let (w, h) = self.preview_size_for(&project);
        let (fps_num, fps_den, playhead) = (
            project.canvas.fps_num,
            project.canvas.fps_den,
            self.state.borrow().playhead,
        );
        let playing = self.engine.borrow().is_playing();
        {
            let mut e = self.engine.borrow_mut();
            let _ = e.pipeline.set_state(gst::State::Paused);
            e.set_output(w, h, fps_num, fps_den);
            if let Err(err) = e.rebuild(&project) {
                drop(e);
                self.toast(&format!("Preview problem: {err}"));
                return;
            }
        }
        let e = self.engine.borrow();
        let _ = e.pipeline.state(gst::ClockTime::from_mseconds(500));
        e.seek(playhead, true);
        if playing {
            e.play();
        }
        drop(e);
        if let Some(w) = self.w.get() {
            w.guides.queue_draw();
        }
    }

    pub fn schedule_rebuild(self: &Rc<Self>) {
        if let Some(id) = self.rebuild_pending.take() {
            id.remove();
        }
        let a = self.clone();
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(180), move || {
            a.rebuild_pending.set(None);
            a.rebuild_now();
        });
        self.rebuild_pending.set(Some(id));
    }

    pub fn toggle_play(self: &Rc<Self>) {
        let playing = self.engine.borrow().is_playing();
        if playing {
            self.engine.borrow().pause();
        } else {
            let (ph, dur) = {
                let s = self.state.borrow();
                (s.playhead, s.project.duration())
            };
            if dur <= 0.0 {
                self.toast("Add some media first");
                return;
            }
            if ph >= dur - 0.05 {
                self.seek(0.0, true);
            }
            self.engine.borrow().play();
        }
        self.update_play_icon();
    }

    fn update_play_icon(&self) {
        let playing = self.engine.borrow().is_playing()
            || self.engine.borrow().pipeline.pending_state() == gst::State::Playing;
        self.w().play.set_icon_name(if playing {
            "media-playback-pause-symbolic"
        } else {
            "media-playback-start-symbolic"
        });
    }

    pub fn seek(self: &Rc<Self>, t: f64, accurate: bool) {
        let t = t.clamp(0.0, self.state.borrow().project.duration().max(0.0));
        self.state.borrow_mut().playhead = t;
        if let Ok(e) = self.engine.try_borrow() {
            e.seek(t, accurate);
        }
        self.update_timecode();
        self.w().timeline.queue_draw();
    }

    pub fn step(self: &Rc<Self>, frames: i32) {
        let (t, f) = {
            let s = self.state.borrow();
            (s.playhead, s.project.canvas.frame())
        };
        self.seek(t + frames as f64 * f, true);
    }

    fn tick(self: &Rc<Self>) {
        // GES spins the main loop while it loads clips during a rebuild;
        // skip this tick if the engine or state is busy.
        if self.engine.try_borrow_mut().is_err() || self.state.try_borrow_mut().is_err() {
            return;
        }
        // Commands from Phosphor.
        let reqs: Vec<_> = match self.requests.borrow().as_ref() {
            Some(rx) => rx.try_iter().collect(),
            None => vec![],
        };
        for r in reqs {
            let reply = self.run_command(r.command);
            let _ = r.reply.send(reply);
        }
        // Playhead.
        let playing = self.engine.borrow().is_playing();
        if playing {
            if let Some(pos) = self.engine.borrow().position() {
                let dur = self.state.borrow().project.duration();
                self.state.borrow_mut().playhead = pos;
                if pos >= dur && dur > 0.0 && self.state.borrow().recorder.is_none() {
                    self.engine.borrow().pause();
                }
                self.follow_playhead();
            }
            self.update_timecode();
            self.w().timeline.queue_draw();
        }
        self.update_play_icon();
        // Narration meter.
        let levels = self.state.borrow().recorder.as_ref().map(|r| r.levels());
        if let Some(l) = levels {
            if let Some(last) = l.last() {
                self.w()
                    .meter
                    .set_value(crate::narration::meter_fraction(*last));
            }
            self.state.borrow_mut().live_levels.extend(l);
            self.w().timeline.queue_draw();
        }
        if let Some((_, _, t)) = self.state.borrow().flash {
            if t.elapsed().as_millis() < 900 {
                self.w().timeline.queue_draw();
            }
        }
    }

    fn follow_playhead(&self) {
        let (ph, pps, scroll) = {
            let s = self.state.borrow();
            (s.playhead, s.pps, s.scroll)
        };
        let width = (self.w().timeline.width() as f64 - timeline_view::LABEL_W).max(100.0);
        let visible = width / pps;
        if ph > scroll + visible * 0.92 || ph < scroll {
            self.w().hscroll.set_value((ph - visible * 0.1).max(0.0));
        }
    }

    pub fn zoom(self: &Rc<Self>, factor: f64, around: Option<f64>) {
        {
            let mut s = self.state.borrow_mut();
            let anchor = around.unwrap_or(s.playhead);
            let before = (anchor - s.scroll) * s.pps;
            s.pps = (s.pps * factor).clamp(2.0, 800.0);
            s.scroll = (anchor - before / s.pps).max(0.0);
        }
        self.update_scroll_range();
        self.w().timeline.queue_draw();
    }

    pub fn update_scroll_range(&self) {
        let (dur, pps, scroll) = {
            let s = self.state.borrow();
            (s.project.duration(), s.pps, s.scroll)
        };
        let width = (self.w().timeline.width() as f64 - timeline_view::LABEL_W).max(100.0);
        let page = width / pps;
        let adj = &self.w().hscroll;
        adj.set_upper(dur + page * 0.5 + 5.0);
        adj.set_page_size(page);
        adj.set_step_increment(page / 20.0);
        adj.set_page_increment(page * 0.8);
        if (adj.value() - scroll).abs() > 1e-6 {
            adj.set_value(scroll);
        }
    }

    fn update_timecode(&self) {
        let s = self.state.borrow();
        let fps = s.project.canvas.fps();
        let t = s.playhead;
        let total_frames = (t * fps).round() as u64;
        let fr = fps.round().max(1.0) as u64;
        let f = total_frames % fr;
        let secs = total_frames / fr;
        self.w().timecode.set_text(&format!(
            "{:02}:{:02}:{:02}:{:02}",
            secs / 3600,
            (secs / 60) % 60,
            secs % 60,
            f
        ));
    }

    pub fn update_title(&self) {
        let s = self.state.borrow();
        let name = s
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| s.project.name.clone());
        let c = &s.project.canvas;
        self.w().title.set_subtitle(&format!(
            "{}{}  ·  {}×{} {:.3} fps  ·  {}",
            name,
            if s.dirty { " •" } else { "" },
            c.width,
            c.height,
            c.fps(),
            fmt_dur(s.project.duration())
        ));
    }

    pub fn refresh_all(self: &Rc<Self>) {
        self.update_title();
        self.update_timecode();
        self.update_scroll_range();
        inspector::rebuild(self);
        self.w().timeline.queue_draw();
    }

    // ------------------------------------------------------------ narration

    pub fn set_recording(self: &Rc<Self>, on: bool) {
        if on {
            if self.state.borrow().recorder.is_some() {
                return;
            }
            let start = self.state.borrow().playhead;
            match Recorder::start(start) {
                Ok(r) => {
                    {
                        let mut s = self.state.borrow_mut();
                        s.recorder = Some(r);
                        s.live_levels.clear();
                        s.project.narration.muted = true;
                    }
                    self.rebuild_now();
                    self.engine.borrow().play();
                    self.toast("Recording narration. Press the red button again to stop.");
                }
                Err(e) => {
                    self.toast(&format!("Can't record: {e}"));
                    self.w().record.set_active(false);
                }
            }
        } else {
            let rec = self.state.borrow_mut().recorder.take();
            self.engine.borrow().pause();
            self.state.borrow_mut().project.narration.muted = false;
            self.w().meter.set_value(0.0);
            if let Some(r) = rec {
                let start = r.start_at;
                match r.stop() {
                    Ok((path, len)) => {
                        let clip = Clip {
                            id: 0,
                            kind: ClipKind::Media {
                                path: path.display().to_string(),
                                has_video: false,
                                has_audio: true,
                                src_w: 0,
                                src_h: 0,
                                src_duration: len,
                            },
                            start,
                            inpoint: 0.0,
                            duration: len,
                            grade: Default::default(),
                            desqueeze: Default::default(),
                            volume: 1.0,
                            muted: false,
                            fx: Default::default(),
                        };
                        self.edit(|p| {
                            // A new take replaces what it records over.
                            edit::delete_range(
                                p,
                                start,
                                start + len,
                                Scope::One(TrackRef::Narration),
                            );
                            let nid = p.new_id();
                            p.narration.clips.push(Clip { id: nid, ..clip });
                            p.narration.sort();
                        });
                        self.toast(&format!(
                            "Narration saved ({:.1} s) to {}",
                            len,
                            path.display()
                        ));
                    }
                    Err(e) => self.toast(&format!("Recording failed: {e}")),
                }
            }
            self.state.borrow_mut().live_levels.clear();
        }
    }

    // ------------------------------------------------------------ files

    pub fn open(self: &Rc<Self>, path: &Path) {
        match Project::load(path) {
            Ok(p) => {
                {
                    let mut s = self.state.borrow_mut();
                    s.project = p;
                    s.path = Some(path.to_path_buf());
                    s.undo.clear();
                    s.redo.clear();
                    s.dirty = false;
                    s.playhead = 0.0;
                    s.selection = None;
                    s.selected_clip = None;
                    s.settings.add_recent(&path.display().to_string());
                }
                self.rebuild_now();
                self.refresh_all();
            }
            Err(e) => self.toast(&format!("Couldn't open {}: {e}", path.display())),
        }
    }

    pub fn save(self: &Rc<Self>, ask: bool) {
        let path = self.state.borrow().path.clone();
        match (path, ask) {
            (Some(p), false) => self.save_to(&p),
            _ => dialogs::save_project(self),
        }
    }

    pub fn save_to(self: &Rc<Self>, path: &Path) {
        let path = if path.extension().is_none() {
            path.with_extension("pfilm")
        } else {
            path.to_path_buf()
        };
        let r = self.state.borrow().project.save(&path);
        match r {
            Ok(()) => {
                let mut s = self.state.borrow_mut();
                s.path = Some(path.clone());
                s.dirty = false;
                s.settings.add_recent(&path.display().to_string());
                drop(s);
                self.update_title();
                self.toast(&format!("Saved {}", path.display()));
            }
            Err(e) => self.toast(&format!("Couldn't save: {e}")),
        }
    }

    // ------------------------------------------------------------ Phosphor control

    pub fn set_control(self: &Rc<Self>, on: bool) {
        if on {
            match crate::commands::serve() {
                Ok((server, rx)) => {
                    *self.server.borrow_mut() = Some(server);
                    *self.requests.borrow_mut() = Some(rx);
                }
                Err(e) => self.toast(&format!("Couldn't open the Phosphor link: {e}")),
            }
        } else {
            *self.server.borrow_mut() = None;
            *self.requests.borrow_mut() = None;
        }
    }

    /// The command bus. Every arm reuses the same functions as the UI.
    pub fn run_command(self: &Rc<Self>, c: Command) -> Reply {
        use serde_json::json;
        match c {
            Command::Ping => Reply::ok(json!("pong")),
            Command::ListCommands => Reply::ok(json!(crate::commands::catalogue()
                .iter()
                .map(|(n, d, e)| json!({"cmd": n, "what": d, "example": e}))
                .collect::<Vec<_>>())),
            Command::Status => {
                let s = self.state.borrow();
                let clips: Vec<_> = Project::all_tracks()
                    .into_iter()
                    .flat_map(|t| {
                        s.project.track(t).clips.iter().map(move |c| {
                            json!({"id": c.id, "track": t.label(), "name": c.name(),
                                   "start": c.start, "duration": c.duration})
                        })
                    })
                    .collect();
                Reply::ok(
                    json!({"duration": s.project.duration(), "playhead": s.playhead,
                    "playing": self.engine.borrow().is_playing(), "clips": clips,
                    "canvas": [s.project.canvas.width, s.project.canvas.height]}),
                )
            }
            Command::Play => {
                if !self.engine.borrow().is_playing() {
                    self.toggle_play();
                }
                Reply::ok(json!(null))
            }
            Command::Pause => {
                self.engine.borrow().pause();
                Reply::ok(json!(null))
            }
            Command::Seek { t } => {
                self.seek(t, true);
                Reply::ok(json!(null))
            }
            Command::AddMedia { path, track, at } => {
                let p = PathBuf::from(&path);
                if !p.exists() {
                    return Reply::err(format!("no such file: {path}"));
                }
                let at = at.unwrap_or_else(|| self.state.borrow().project.video.end());
                self.import(vec![p], track.unwrap_or(TrackRef::Video), at);
                Reply::ok(json!("adding"))
            }
            Command::Cut { a, b, scope } => {
                let cb = self.edit(|p| edit::delete_range(p, a, b, scope));
                self.state.borrow_mut().clipboard = cb;
                Reply::ok(json!(null))
            }
            Command::Copy { a, b, scope } => {
                let cb = edit::copy_range(&self.state.borrow().project, a, b, scope);
                self.state.borrow_mut().clipboard = cb;
                Reply::ok(json!(null))
            }
            Command::Delete { a, b, scope } => {
                self.edit(|p| edit::delete_range(p, a, b, scope));
                Reply::ok(json!(null))
            }
            Command::Paste { at } => {
                let cb = self.state.borrow().clipboard.clone();
                if cb.is_empty() {
                    return Reply::err("clipboard is empty");
                }
                let ids = self.edit(|p| edit::paste(p, &cb, at));
                Reply::ok(json!(ids))
            }
            Command::Split { t } => {
                self.edit(|p| edit::split_at(p, t, Scope::All));
                Reply::ok(json!(null))
            }
            Command::SetDuration { id, seconds } => {
                match self.edit(|p| edit::set_duration(p, id, seconds)) {
                    Ok(l) => Reply::ok(json!(l)),
                    Err(e) => Reply::err(e),
                }
            }
            Command::Grade {
                id,
                temperature,
                tint,
                brightness,
                shadows,
                highlights,
            } => {
                let r = self.edit(|p| {
                    let (_, c) = p.find_mut(id).ok_or("no such clip")?;
                    let g = &mut c.grade;
                    if let Some(v) = temperature {
                        g.temperature = v;
                    }
                    if let Some(v) = tint {
                        g.tint = v;
                    }
                    if let Some(v) = brightness {
                        g.brightness = v;
                    }
                    if let Some(v) = shadows {
                        g.shadows = v;
                    }
                    if let Some(v) = highlights {
                        g.highlights = v;
                    }
                    *g = g.clone().clamped();
                    Ok::<_, &str>(())
                });
                r.map(|_| Reply::ok(json!(null))).unwrap_or_else(Reply::err)
            }
            Command::Lut { id, path, strength } => {
                if let Some(p) = &path {
                    if let Err(e) = crate::lut::load(Path::new(p)) {
                        return Reply::err(e.to_string());
                    }
                }
                let r = self.edit(|p| {
                    let (_, c) = p.find_mut(id).ok_or("no such clip")?;
                    c.grade.lut = path.clone();
                    if let Some(s) = strength {
                        c.grade.lut_strength = s.clamp(0.0, 1.0);
                    }
                    Ok::<_, &str>(())
                });
                r.map(|_| Reply::ok(json!(null))).unwrap_or_else(Reply::err)
            }
            Command::Desqueeze {
                id,
                factor,
                lens_coverage,
                footage_area,
                crop_to_aspect,
            } => {
                if factor != 1.0
                    && !(crate::desqueeze::MIN_FACTOR..=crate::desqueeze::MAX_FACTOR)
                        .contains(&factor)
                {
                    return Reply::err("factor must be 1.0 (off) or 1.01 to 3.00");
                }
                let r = self.edit(|p| {
                    let (_, c) = p.find_mut(id).ok_or("no such clip")?;
                    c.desqueeze.factor = factor;
                    if let Some(v) = lens_coverage {
                        c.desqueeze.lens_coverage = v;
                    }
                    if let Some(v) = footage_area {
                        c.desqueeze.footage_area = v;
                    }
                    c.desqueeze.crop_to_aspect = crop_to_aspect;
                    Ok::<_, &str>(())
                });
                r.map(|_| Reply::ok(json!(null))).unwrap_or_else(Reply::err)
            }
            Command::DesqueezeAll {
                factor,
                lens_coverage,
                footage_area,
            } => {
                if factor != 1.0
                    && !(crate::desqueeze::MIN_FACTOR..=crate::desqueeze::MAX_FACTOR)
                        .contains(&factor)
                {
                    return Reply::err("factor must be 1.0 (off) or 1.01 to 3.00");
                }
                let n = self.edit(|p| {
                    let mut d = crate::desqueeze::Desqueeze {
                        factor,
                        ..Default::default()
                    };
                    if let Some(v) = lens_coverage {
                        d.lens_coverage = v;
                    }
                    if let Some(v) = footage_area {
                        d.footage_area = v;
                    }
                    let mut n = 0;
                    for c in p.video.clips.iter_mut() {
                        if matches!(
                            c.kind,
                            ClipKind::Media {
                                has_video: true,
                                ..
                            }
                        ) {
                            c.desqueeze = d.clone();
                            n += 1;
                        }
                    }
                    p.lens = if factor > 1.0 { Some(d) } else { None };
                    n
                });
                Reply::ok(json!({ "clips": n }))
            }
            Command::SyncAudio {
                reference: _,
                other,
            } => {
                self.sync_clip(other, false);
                Reply::ok(json!("syncing"))
            }
            Command::TitleAdd {
                text,
                kind,
                font,
                at,
                seconds,
                animation,
            } => {
                let mut spec = match kind {
                    Some(crate::titles::TitleKind::Credits) => {
                        crate::titles::TitleSpec::credits(&text)
                    }
                    _ => crate::titles::TitleSpec {
                        text,
                        ..Default::default()
                    },
                };
                if let Some(f) = font {
                    spec.font_family = f;
                }
                if let Some(a) = animation {
                    spec.animation = a;
                }
                let at = at.unwrap_or_else(|| self.state.borrow().playhead);
                let id = self.add_title(spec, at, seconds.unwrap_or(5.0));
                Reply::ok(json!({"id": id}))
            }
            Command::TitleEdit {
                id,
                text,
                font,
                size,
            } => {
                let r = self.edit(|p| match p.find_mut(id) {
                    Some((
                        _,
                        Clip {
                            kind: ClipKind::Title(t),
                            ..
                        },
                    )) => {
                        if let Some(v) = text {
                            t.text = v;
                        }
                        if let Some(v) = font {
                            t.font_family = v;
                        }
                        if let Some(v) = size {
                            t.size = v.clamp(0.02, 0.3);
                        }
                        Ok(())
                    }
                    _ => Err("no title with that id"),
                });
                r.map(|_| Reply::ok(json!(null))).unwrap_or_else(Reply::err)
            }
            Command::TitleAnimate { id, animation } => {
                let r = self.edit(|p| match p.find_mut(id) {
                    Some((
                        _,
                        Clip {
                            kind: ClipKind::Title(t),
                            ..
                        },
                    )) => {
                        t.animation = animation;
                        Ok(())
                    }
                    _ => Err("no title with that id"),
                });
                r.map(|_| Reply::ok(json!(null))).unwrap_or_else(Reply::err)
            }
            Command::Export {
                path,
                preset,
                keep_pixels,
            } => {
                match dialogs::start_export(self, preset, PathBuf::from(path), keep_pixels, None) {
                    Ok(()) => Reply::ok(json!("exporting")),
                    Err(e) => Reply::err(e),
                }
            }
            Command::Save { path } => {
                self.save_to(Path::new(&path));
                Reply::ok(json!(null))
            }
            Command::Open { path } => {
                self.open(Path::new(&path));
                Reply::ok(json!(null))
            }
            Command::Undo => {
                self.undo();
                Reply::ok(json!(null))
            }
        }
    }
}

pub fn clip_from_info(path: &Path, info: &crate::media::MediaInfo) -> Option<Clip> {
    let v = info.video.clone();
    let kind = if info.is_image {
        let v = v?;
        ClipKind::Image {
            path: path.display().to_string(),
            src_w: v.width,
            src_h: v.height,
        }
    } else {
        if v.is_none() && info.audio_streams == 0 {
            return None;
        }
        ClipKind::Media {
            path: path.display().to_string(),
            has_video: v.is_some(),
            has_audio: info.audio_streams > 0,
            src_w: v.as_ref().map(|v| v.width).unwrap_or(0),
            src_h: v.as_ref().map(|v| v.height).unwrap_or(0),
            src_duration: info.duration,
        }
    };
    let duration = if info.is_image {
        5.0
    } else {
        info.duration.max(crate::project::MIN_LEN)
    };
    Some(Clip {
        id: 0,
        kind,
        start: 0.0,
        inpoint: 0.0,
        duration,
        grade: Default::default(),
        desqueeze: Default::default(),
        volume: 1.0,
        muted: false,
        fx: Default::default(),
    })
}

pub fn media_path(c: &Clip) -> Option<String> {
    match &c.kind {
        ClipKind::Media {
            path,
            has_audio: true,
            ..
        } => Some(path.clone()),
        _ => None,
    }
}

/// The video-track clip with sound that overlaps `o` most (or is nearest).
pub fn best_reference(p: &Project, o: &Clip) -> Option<Clip> {
    p.video
        .clips
        .iter()
        .filter(|c| media_path(c).is_some())
        .max_by(|a, b| {
            let ov = |c: &Clip| {
                (c.end().min(o.end()) - c.start.max(o.start)).max(-(c.start - o.start).abs())
            };
            ov(a)
                .partial_cmp(&ov(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .cloned()
}

pub fn fps_fraction(fps: f64) -> (i32, i32) {
    for (n, d) in [
        (24000, 1001),
        (30000, 1001),
        (60000, 1001),
        (120000, 1001),
        (48000, 1001),
    ] {
        if (fps - n as f64 / d as f64).abs() < 0.005 {
            return (n, d);
        }
    }
    ((fps * 1000.0).round() as i32, 1000)
}

pub fn fmt_dur(s: f64) -> String {
    let t = s.max(0.0).round() as u64;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}
