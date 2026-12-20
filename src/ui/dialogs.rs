// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! File pickers, Export, Codecs, Preferences, About.

use super::App;
use crate::export::{Disc, Preset};
use crate::project::TrackRef;
use adw::prelude::*;
use gst::prelude::*;
use gtk::{gio, glib};
use std::path::PathBuf;
use std::rc::Rc;

fn filter(name: &str, patterns: &[&str]) -> gtk::FileFilter {
    let f = gtk::FileFilter::new();
    f.set_name(Some(name));
    for p in patterns {
        f.add_pattern(p);
        f.add_pattern(&p.to_uppercase());
    }
    f
}

fn filters(list: &[gtk::FileFilter]) -> gio::ListStore {
    let s = gio::ListStore::new::<gtk::FileFilter>();
    for f in list {
        s.append(f);
    }
    s
}

fn start_dir(app: &App) -> Option<gio::File> {
    app.state
        .borrow()
        .settings
        .last_dir
        .as_ref()
        .map(gio::File::for_path)
        .or_else(|| dirs::video_dir().map(gio::File::for_path))
}

fn remember_dir(app: &App, p: &std::path::Path) {
    if let Some(d) = p.parent() {
        app.state.borrow_mut().settings.last_dir = Some(d.display().to_string());
    }
}

pub fn pick_media(app: &Rc<App>, lane: TrackRef, at: f64) {
    let media = filter(
        "Video, sound and pictures",
        &[
            "*.mov", "*.mp4", "*.mkv", "*.m2ts", "*.mts", "*.wav", "*.flac", "*.mp3", "*.m4a",
            "*.aac", "*.ogg", "*.opus", "*.png", "*.jpg", "*.jpeg", "*.webp", "*.tif", "*.tiff",
        ],
    );
    let all = filter("All files", &["*"]);
    let d = gtk::FileDialog::builder()
        .title("Add media")
        .modal(true)
        .filters(&filters(&[media, all]))
        .build();
    if let Some(f) = start_dir(app) {
        d.set_initial_folder(Some(&f));
    }
    let a = app.clone();
    d.open_multiple(Some(&app.w().window), gio::Cancellable::NONE, move |res| {
        let Ok(list) = res else { return };
        let paths: Vec<PathBuf> = (0..list.n_items())
            .filter_map(|i| {
                list.item(i)
                    .and_downcast::<gio::File>()
                    .and_then(|f| f.path())
            })
            .collect();
        if let Some(p) = paths.first() {
            remember_dir(&a, p);
        }
        a.import(paths, lane, at);
    });
}

pub fn pick_lut(app: &Rc<App>, id: u64) {
    let d = gtk::FileDialog::builder()
        .title("Choose a LUT (.cube or .lut)")
        .modal(true)
        .filters(&filters(&[filter("LUTs", &["*.cube", "*.lut"])]))
        .build();
    let a = app.clone();
    d.open(Some(&app.w().window), gio::Cancellable::NONE, move |res| {
        let Some(path) = res.ok().and_then(|f| f.path()) else {
            return;
        };
        match crate::lut::load(&path) {
            Ok(l) => {
                let p = path.display().to_string();
                a.edit(|pr| {
                    if let Some((_, c)) = pr.find_mut(id) {
                        c.grade.lut = Some(p);
                    }
                });
                a.toast(&format!(
                    "LUT \u{201c}{}\u{201d} ({}³) applied",
                    l.title, l.size
                ));
            }
            Err(e) => a.toast(&format!("That LUT can't be used: {e}")),
        }
    });
}

pub fn open_project(app: &Rc<App>) {
    let d = gtk::FileDialog::builder()
        .title("Open project")
        .modal(true)
        .filters(&filters(&[filter("Phosphor Film projects", &["*.pfilm"])]))
        .build();
    let a = app.clone();
    d.open(Some(&app.w().window), gio::Cancellable::NONE, move |res| {
        if let Some(p) = res.ok().and_then(|f| f.path()) {
            a.open(&p);
        }
    });
}

pub fn save_project(app: &Rc<App>) {
    let d = gtk::FileDialog::builder()
        .title("Save project")
        .modal(true)
        .initial_name("My film.pfilm")
        .build();
    if let Some(f) = start_dir(app) {
        d.set_initial_folder(Some(&f));
    }
    let a = app.clone();
    d.save(Some(&app.w().window), gio::Cancellable::NONE, move |res| {
        if let Some(p) = res.ok().and_then(|f| f.path()) {
            a.save_to(&p);
        }
    });
}

pub fn confirm(app: &Rc<App>, heading: &str, body: &str, yes: &str, f: Box<dyn Fn()>) {
    let d = adw::AlertDialog::new(Some(heading), Some(body));
    d.add_responses(&[("cancel", "Cancel"), ("yes", yes)]);
    d.set_response_appearance("yes", adw::ResponseAppearance::Suggested);
    d.connect_response(None, move |_, r| {
        if r == "yes" {
            f();
        }
    });
    d.present(Some(&app.w().window));
}

pub fn save_lens(app: &Rc<App>, d: &crate::desqueeze::Desqueeze) {
    let dlg = adw::AlertDialog::new(
        Some("Save as one of My lenses"),
        Some("Name it so you can pick it again for any clip."),
    );
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let name = gtk::Entry::new();
    name.set_placeholder_text(Some("e.g. Old projection adapter on 50mm"));
    if let Some(n) = &d.lens_name {
        name.set_text(n);
    }
    let notes = gtk::Entry::new();
    notes.set_placeholder_text(Some("Notes (optional): focus quirks, best taking lens…"));
    bx.append(&name);
    bx.append(&notes);
    bx.append(&gtk::Label::new(Some(&format!(
        "{:.2}x · covers {} · trims {:.0}% corners",
        d.factor,
        d.lens_coverage.label(),
        d.vignette_crop * 100.0
    ))));
    dlg.set_extra_child(Some(&bx));
    dlg.add_responses(&[("cancel", "Cancel"), ("save", "Save lens")]);
    dlg.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    let a = app.clone();
    let d = d.clone();
    dlg.connect_response(None, move |_, r| {
        if r != "save" {
            return;
        }
        let lens = crate::desqueeze::Lens {
            name: name.text().trim().to_string(),
            factor: d.factor,
            coverage: d.lens_coverage,
            vignette_crop: d.vignette_crop,
            notes: notes.text().to_string(),
        };
        if let Err(e) = lens.validate() {
            a.toast(&e);
            return;
        }
        {
            let mut s = a.state.borrow_mut();
            s.settings.lenses.retain(|l| l.name != lens.name);
            s.settings.lenses.push(lens.clone());
            s.settings.save();
        }
        a.toast(&format!("Saved \u{201c}{}\u{201d}", lens.name));
        super::inspector::rebuild(&a);
    });
    dlg.present(Some(&app.w().window));
}

// ---------------------------------------------------------------- export

const PRESETS: &[(&str, &str)] = &[
    (
        "Blu-ray player ready",
        "1080p H.264, AC-3 sound, up to 40 Mbit/s. Plays on Blu-ray players once authored.",
    ),
    (
        "Blu-ray archive (fill the disc)",
        "Full resolution HEVC 10-bit, sized to just fit the disc as a data disc.",
    ),
    (
        "Jellyfin / streaming (HEVC)",
        "High quality, small files. Best for Jellyfin and modern TVs.",
    ),
    (
        "Jellyfin / streaming (H.264)",
        "Plays on almost anything, including older TVs and browsers.",
    ),
];

fn preset_of(i: u32, disc: u32) -> Preset {
    let disc = [Disc::Bd25, Disc::Bd50, Disc::Bd100][disc.min(2) as usize];
    match i {
        0 => Preset::BluRayPlayer { disc },
        1 => Preset::BluRayArchive { disc },
        2 => Preset::Jellyfin { hevc: true },
        _ => Preset::Jellyfin { hevc: false },
    }
}

pub fn export(app: &Rc<App>) {
    let dur = app.state.borrow().project.duration();
    if dur <= 0.0 {
        app.toast("Add something to the timeline first");
        return;
    }
    let dlg = adw::Dialog::builder()
        .title("Export")
        .content_width(560)
        .build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 12);
    bx.set_margin_top(12);
    bx.set_margin_bottom(18);
    bx.set_margin_start(18);
    bx.set_margin_end(18);
    let names: Vec<&str> = PRESETS.iter().map(|p| p.0).collect();
    let preset = gtk::DropDown::from_strings(&names);
    let disc = gtk::DropDown::from_strings(&[
        "BD-25 (25 GB)",
        "BD-50 (50 GB, M-DISC DL)",
        "BD-XL (100 GB)",
    ]);
    disc.set_selected(1);
    let desc = gtk::Label::new(None);
    desc.set_wrap(true);
    desc.set_xalign(0.0);
    desc.add_css_class("dim-label");
    let summary = gtk::Label::new(None);
    summary.set_wrap(true);
    summary.set_xalign(0.0);
    summary.set_selectable(true);
    let progress = gtk::ProgressBar::new();
    progress.set_show_text(true);
    progress.set_visible(false);
    let squeeze = crate::anamorphic::uniform_squeeze(&app.state.borrow().project);
    let keep = gtk::Switch::new();
    keep.set_valign(gtk::Align::Center);
    let keep_row =
        super::inspector_labelled("Keep recorded pixels (anamorphic flag, no resize)", &keep);
    keep_row.set_tooltip_text(Some(
        "Stores the squeezed frames untouched with an aspect flag; Jellyfin, mpv and VLC stretch them on playback. \
         Sharper and smaller. Not for Blu-ray player discs.",
    ));
    keep_row.set_visible(false);
    let go = gtk::Button::with_label("Choose where to save…");
    go.add_css_class("suggested-action");
    go.add_css_class("pill");
    bx.append(&super::inspector_labelled("What for", &preset));
    let disc_row = super::inspector_labelled("Disc", &disc);
    bx.append(&disc_row);
    bx.append(&keep_row);
    bx.append(&desc);
    bx.append(&summary);
    bx.append(&progress);
    bx.append(&go);
    tv.set_content(Some(&bx));
    dlg.set_child(Some(&tv));

    let update = {
        let app = app.clone();
        let (preset, disc, desc, summary, go, disc_row) = (
            preset.clone(),
            disc.clone(),
            desc.clone(),
            summary.clone(),
            go.clone(),
            disc_row.clone(),
        );
        let (keep, keep_row) = (keep.clone(), keep_row.clone());
        Rc::new(move || {
            let i = preset.selected();
            disc_row.set_visible(i < 2);
            desc.set_text(PRESETS[i as usize].1);
            let p = preset_of(i, disc.selected());
            let (dur, w, h) = {
                let s = app.state.borrow();
                (
                    s.project.duration(),
                    s.project.canvas.width,
                    s.project.canvas.height,
                )
            };
            keep_row.set_visible(squeeze.is_some() && i != 0);
            let planned = crate::export::plan(p, dur, w, h, &crate::codecs::available_factories())
                .and_then(|pl| match (keep.is_active() && i != 0, squeeze) {
                    (true, Some(f)) => crate::export::keep_recorded_pixels(pl, w, h, f),
                    _ => Ok(pl),
                });
            match planned {
                Ok(plan) => {
                    let mut t = format!(
                        "{} × {} · {} via {}{}\n",
                        plan.width,
                        plan.height,
                        if plan.codec == crate::export::Codec::H264 {
                            "H.264"
                        } else {
                            "HEVC 10-bit"
                        },
                        plan.video_factory,
                        if plan.uses_gpu { " (GPU)" } else { " (CPU)" }
                    );
                    match (plan.video_kbps, plan.constant_quality) {
                        (Some(k), _) => {
                            t.push_str(&format!("{:.1} Mbit/s video · ", k as f64 / 1000.0))
                        }
                        (None, Some(q)) => t.push_str(&format!("constant quality {q} · ")),
                        _ => {}
                    }
                    t.push_str(&format!(
                        "{} at {} kbit/s · .{}",
                        plan.audio_factory, plan.audio_kbps, plan.extension
                    ));
                    if let Some(b) = plan.estimated_bytes {
                        t.push_str(&format!(
                            "\nAbout {:.1} GB for {}",
                            b / 1e9,
                            super::fmt_dur(dur)
                        ));
                    }
                    for n in &plan.notes {
                        t.push_str(&format!("\n• {n}"));
                    }
                    summary.set_text(&t);
                    go.set_sensitive(true);
                }
                Err(e) => {
                    summary.set_text(&format!("Can't export this way: {e}"));
                    go.set_sensitive(false);
                }
            }
        })
    };
    update();
    let u = update.clone();
    preset.connect_selected_notify(move |_| u());
    let u = update.clone();
    disc.connect_selected_notify(move |_| u());
    let u = update.clone();
    keep.connect_active_notify(move |_| u());

    let a = app.clone();
    let dlg2 = dlg.clone();
    go.connect_clicked(move |go| {
        let p = preset_of(preset.selected(), disc.selected());
        let keep_on = keep.is_active() && preset.selected() != 0;
        let ext = crate::export::plan(p, 1.0, 1920, 1080, &crate::codecs::available_factories())
            .map(|pl| pl.extension)
            .unwrap_or("mkv");
        let stem = a
            .state
            .borrow()
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "My film".into());
        let fd = gtk::FileDialog::builder()
            .title("Export to")
            .modal(true)
            .initial_name(format!("{stem}.{ext}"))
            .build();
        if let Some(f) = dirs::video_dir().map(gio::File::for_path) {
            fd.set_initial_folder(Some(&f));
        }
        let a2 = a.clone();
        let progress = progress.clone();
        let go = go.clone();
        let dlg3 = dlg2.clone();
        fd.save(Some(&a.w().window), gio::Cancellable::NONE, move |res| {
            let Some(path) = res.ok().and_then(|f| f.path()) else {
                return;
            };
            progress.set_visible(true);
            go.set_sensitive(false);
            if let Err(e) = start_export(
                &a2,
                p,
                path,
                keep_on,
                Some((progress.clone(), dlg3.clone())),
            ) {
                a2.toast(&e);
                go.set_sensitive(true);
            }
        });
    });
    dlg.present(Some(&app.w().window));
}

/// Start an export. Progress goes to `ui` if given, else to toasts.
pub fn start_export(
    app: &Rc<App>,
    preset: Preset,
    path: PathBuf,
    keep_pixels: bool,
    ui: Option<(gtk::ProgressBar, adw::Dialog)>,
) -> Result<(), String> {
    if app.export_job.borrow().is_some() {
        return Err("An export is already running".into());
    }
    let (project, gpu) = {
        let s = app.state.borrow();
        (s.project.clone(), app.engine.borrow().gpu_grade)
    };
    let dur = project.duration();
    let mut plan = crate::export::plan(
        preset,
        dur,
        project.canvas.width,
        project.canvas.height,
        &crate::codecs::available_factories(),
    )?;
    if keep_pixels {
        let f = crate::anamorphic::uniform_squeeze(&project)
            .ok_or("keep recorded pixels needs every video clip to share one anamorphic squeeze")?;
        plan = crate::export::keep_recorded_pixels(
            plan,
            project.canvas.width,
            project.canvas.height,
            f,
        )?;
    }
    let path = if path.extension().is_none() {
        path.with_extension(plan.extension)
    } else {
        path
    };
    app.engine.borrow().pause();
    let eng = crate::timeline::render(&project, &plan, &path, gpu)?;
    eng.pipeline
        .set_state(gst::State::Playing)
        .map_err(|e| format!("export didn't start: {e}"))?;
    let bus = eng.pipeline.bus().ok_or("no bus")?;
    *app.export_job.borrow_mut() = Some(eng);
    let started = std::time::Instant::now();
    let a = app.clone();
    let path2 = path.clone();
    let watch = bus
        .add_watch_local(move |_, msg| {
            let finish = |a: &Rc<App>, text: String| {
                if let Some(e) = a.export_job.borrow_mut().take() {
                    e.stop();
                }
                a.toast(&text);
                if let Some((p, d)) = &ui {
                    p.set_visible(false);
                    d.close();
                }
            };
            match msg.view() {
                gst::MessageView::Eos(_) => {
                    finish(
                        &a,
                        format!(
                            "Exported {} in {}",
                            path2.display(),
                            super::fmt_dur(started.elapsed().as_secs_f64())
                        ),
                    );
                    return glib::ControlFlow::Break;
                }
                gst::MessageView::Error(e) => {
                    finish(&a, format!("Export failed: {}", e.error()));
                    eprintln!("phosphor-film export: {:?}", e.debug());
                    return glib::ControlFlow::Break;
                }
                _ => {}
            }
            glib::ControlFlow::Continue
        })
        .map_err(|e| e.to_string())?;
    // Progress polling.
    let a = app.clone();
    let ui_p = ui_progress(app);
    glib::timeout_add_local(std::time::Duration::from_millis(300), move || {
        let job = a.export_job.borrow();
        let Some(e) = job.as_ref() else {
            return glib::ControlFlow::Break;
        };
        if let Some(pos) = e.position() {
            let f = (pos / dur.max(0.001)).clamp(0.0, 1.0);
            ui_p(f);
        }
        glib::ControlFlow::Continue
    });
    // Keep the watch alive with the job.
    std::mem::forget(watch);
    Ok(())
}

fn ui_progress(app: &Rc<App>) -> impl Fn(f64) {
    let w = app.w().window.clone();
    move |f: f64| {
        w.set_title(Some(&format!(
            "Exporting {:.0}% · Phosphor Film",
            f * 100.0
        )));
        if f >= 0.999 {
            w.set_title(Some("Phosphor Film"));
        }
    }
}

// ---------------------------------------------------------------- codecs

pub fn codecs(app: &Rc<App>) {
    let dlg = adw::PreferencesDialog::new();
    dlg.set_title("Codecs and GPU");
    let page = adw::PreferencesPage::new();
    let intro = adw::PreferencesGroup::new();
    intro.set_description(Some(
        "Phosphor Film includes no patented or proprietary codecs. It uses the ones already on your \
         system. For anything missing, read the notice, and if you choose to install it, copy the \
         command into a terminal yourself. Film never installs or downloads codecs.",
    ));
    page.add(&intro);
    let group = adw::PreferencesGroup::new();
    group.set_title("What this machine can do");
    let mut needs_install = false;
    for st in crate::codecs::check() {
        let row = adw::ExpanderRow::new();
        row.set_title(st.need.title);
        let ok = st.satisfied();
        if !ok && st.need.licence != crate::codecs::Licence::Free {
            needs_install = true;
        }
        row.set_subtitle(if ok {
            "Available"
        } else if st.need.essential {
            "Missing: needed for camera files"
        } else {
            "Not installed (optional)"
        });
        let icon = gtk::Image::from_icon_name(if ok {
            "emblem-ok-symbolic"
        } else if st.need.essential {
            "dialog-warning-symbolic"
        } else {
            "list-remove-symbolic"
        });
        row.add_prefix(&icon);
        let detail = gtk::Label::new(Some(&format!(
            "{}\n\nLicence: {}\nProvided by: {}",
            st.need.why,
            st.need.licence.notice(),
            st.need.elements.join(", ")
        )));
        detail.set_wrap(true);
        detail.set_xalign(0.0);
        detail.set_margin_start(12);
        detail.set_margin_end(12);
        detail.set_margin_top(8);
        detail.set_margin_bottom(8);
        row.add_row(&detail);
        group.add(&row);
    }
    page.add(&group);

    let inst = adw::PreferencesGroup::new();
    inst.set_title("Install the patented-format codecs (optional)");
    let distro = crate::codecs::detect_distro();
    inst.set_description(Some(&format!(
        "Detected: {distro:?}. These packages carry H.264, HEVC and AAC (patented formats) and \
         FFmpeg's independent ProRes decoder. Whether you need a patent licence depends on where \
         you live and how you use them; Phosphor Film can't decide that for you. See docs/CODECS.md."
    )));
    let agree = adw::SwitchRow::new();
    agree.set_title("I've read the notice and want to see the commands");
    inst.add(&agree);
    let cmds = crate::codecs::install_commands(distro).join("\n");
    let view = gtk::Label::new(Some(&cmds));
    view.set_selectable(true);
    view.set_wrap(true);
    view.set_xalign(0.0);
    view.add_css_class("phosphor-readout");
    view.add_css_class("card");
    view.set_margin_top(8);
    view.set_visible(false);
    let copy = gtk::Button::with_label("Copy commands");
    copy.set_visible(false);
    let c2 = cmds.clone();
    copy.connect_clicked(move |b| b.clipboard().set_text(&c2));
    let (v2, cp2) = (view.clone(), copy.clone());
    agree.connect_active_notify(move |r| {
        v2.set_visible(r.is_active());
        cp2.set_visible(r.is_active());
    });
    inst.add(&view);
    inst.add(&copy);
    page.add(&inst);
    let _ = needs_install;
    let gpu = adw::PreferencesGroup::new();
    gpu.set_title("GPU");
    let grade = app.engine.borrow().gpu_grade;
    let r = adw::ActionRow::new();
    r.set_title("Grade (LUT, white balance…)");
    r.set_subtitle(if grade {
        "On the GPU (OpenGL)"
    } else {
        "On the CPU (OpenGL not available)"
    });
    gpu.add(&r);
    let r = adw::ActionRow::new();
    r.set_title("Decode");
    r.set_subtitle(if crate::codecs::element_exists("nvh265dec") {
        "NVIDIA NVDEC available (HEVC and 8-bit H.264). 4:2:2 H.264 still decodes on the CPU on RTX 40 and older."
    } else {
        "No NVIDIA decoder found: decoding on the CPU."
    });
    gpu.add(&r);
    page.add(&gpu);
    dlg.add(&page);
    dlg.present(Some(&app.w().window));
}

// ---------------------------------------------------------------- preferences

pub fn preferences(app: &Rc<App>) {
    let dlg = adw::PreferencesDialog::new();
    let page = adw::PreferencesPage::new();
    page.set_title("General");
    let look = adw::PreferencesGroup::new();
    look.set_title("Look and preview");
    let look_row = adw::ComboRow::new();
    look_row.set_title("Look");
    look_row.set_model(Some(&gtk::StringList::new(&["Phosphor Modern", "System"])));
    look_row.set_selected(if app.state.borrow().settings.look == "system" {
        1
    } else {
        0
    });
    let a = app.clone();
    look_row.connect_selected_notify(move |r| {
        let id = if r.selected() == 1 {
            "system"
        } else {
            "modern"
        };
        a.state.borrow_mut().settings.look = id.into();
        if let Some(t) = a.themer.get() {
            t.apply(crate::theme::Look::from_id(id));
        }
    });
    look.add(&look_row);
    let q = adw::ComboRow::new();
    q.set_title("Preview quality");
    q.set_subtitle("Lower is smoother on big 6K files. Export is always full quality.");
    q.set_model(Some(&gtk::StringList::new(&["540p", "720p", "1080p"])));
    let cur = match app.state.borrow().settings.preview_height {
        540 => 0,
        1080 => 2,
        _ => 1,
    };
    q.set_selected(cur);
    let a = app.clone();
    q.connect_selected_notify(move |r| {
        a.state.borrow_mut().settings.preview_height = [540, 720, 1080][r.selected() as usize];
        a.rebuild_now();
    });
    look.add(&q);
    let dec = adw::SwitchRow::new();
    dec.set_title("Use the NVIDIA GPU to decode");
    dec.set_active(app.state.borrow().settings.gpu_decode);
    let a = app.clone();
    dec.connect_active_notify(move |r| {
        a.state.borrow_mut().settings.gpu_decode = r.is_active();
        crate::codecs::set_gpu_decode(r.is_active());
        a.rebuild_now();
    });
    look.add(&dec);
    page.add(&look);

    let link = adw::PreferencesGroup::new();
    link.set_title("Phosphor");
    link.set_description(Some(&format!(
        "Lets Phosphor (or a local GGUF model) drive Film with simple commands. Local only: a \
         socket at {} that only your user can open. Off by default. docs/COMMANDS.md lists the commands.",
        crate::commands::socket_path().display()
    )));
    let ctl = adw::SwitchRow::new();
    ctl.set_title("Let Phosphor control Film");
    ctl.set_active(app.state.borrow().settings.allow_control);
    let a = app.clone();
    ctl.connect_active_notify(move |r| {
        a.state.borrow_mut().settings.allow_control = r.is_active();
        a.set_control(r.is_active());
    });
    link.add(&ctl);
    page.add(&link);

    let lenses = adw::PreferencesGroup::new();
    lenses.set_title("My lenses");
    let list = app.state.borrow().settings.lenses.clone();
    if list.is_empty() {
        lenses.set_description(Some("Save a lens from a clip's Anamorphic settings."));
    }
    for l in list {
        let row = adw::ActionRow::new();
        row.set_title(&l.name);
        row.set_subtitle(&format!(
            "{:.2}x · {} · {}",
            l.factor,
            l.coverage.label(),
            l.notes
        ));
        let del = gtk::Button::from_icon_name("user-trash-symbolic");
        del.set_valign(gtk::Align::Center);
        del.add_css_class("flat");
        let a = app.clone();
        let name = l.name.clone();
        let row2 = row.clone();
        del.connect_clicked(move |_| {
            a.state
                .borrow_mut()
                .settings
                .lenses
                .retain(|x| x.name != name);
            row2.set_visible(false);
        });
        row.add_suffix(&del);
        lenses.add(&row);
    }
    page.add(&lenses);
    dlg.add(&page);
    let a = app.clone();
    dlg.connect_closed(move |_| a.state.borrow().settings.save());
    dlg.present(Some(&app.w().window));
}

pub fn shortcuts(app: &Rc<App>) {
    let text = "Space\tPlay / pause\n←  →\tOne frame back / forward\nHome  End\tStart / end\n\
                Ctrl+X  Ctrl+C  Ctrl+V\tCut, copy, paste at the playhead\nDelete\tDelete range or clip (closes the gap)\n\
                S\tSplit at the playhead\nCtrl+Z  Ctrl+Shift+Z\tUndo / redo\nCtrl+I\tAdd media\nCtrl+T\tAdd title card\n\
                Ctrl+E\tExport\nCtrl+S  Ctrl+O\tSave / open\nCtrl+scroll\tZoom the timeline";
    let d = adw::AlertDialog::new(Some("Keyboard shortcuts"), Some(text));
    d.add_response("ok", "OK");
    d.present(Some(&app.w().window));
}

pub fn about(app: &Rc<App>) {
    let d = adw::AboutDialog::builder()
        .application_name("Phosphor Film")
        .application_icon(super::APP_ID)
        .developer_name("Dennis Walter Godowsky (Cate-Tech)")
        .version(env!("CARGO_PKG_VERSION"))
        .license_type(gtk::License::Gpl30)
        .website("https://github.com/The-Cate-Tech/phosphor-film")
        .issue_url("https://github.com/The-Cate-Tech/phosphor-film/issues")
        .comments("A beginner-first video editor from the Phosphor suite. No telemetry, no accounts, nothing leaves your machine.")
        .copyright("© 2026 Dennis Walter Godowsky")
        .build();
    d.present(Some(&app.w().window));
}

// ---------------------------------------------------------------- anamorphic import

/// Ask once whether a 4:3 / open-gate clip was shot anamorphic.
/// Returns the chosen desqueeze and whether to use it for the whole project
/// (None if the dialog was dismissed).
pub async fn ask_lens(
    app: &Rc<App>,
    name: &str,
    w: u32,
    h: u32,
) -> Option<(crate::desqueeze::Desqueeze, bool)> {
    use crate::desqueeze::{Coverage, Desqueeze, Lens};
    let dlg = adw::AlertDialog::new(
        Some("Shot with an anamorphic lens?"),
        Some(&format!(
            "\u{201c}{name}\u{201d} is {w}×{h} ({:.2}:1). That shape is usually anamorphic. \
             Pick the lens and Film will stretch it back. You can change it later on the clip.",
            w as f64 / h.max(1) as f64
        )),
    );
    let lenses: Vec<Lens> = app.state.borrow().settings.lenses.clone();
    let factors = [1.25, 1.33, 1.35, 1.5, 1.55, 1.6, 1.65, 1.8, 2.0];
    let mut items: Vec<String> = vec!["Normal lens (no squeeze)".into()];
    items.extend(
        lenses
            .iter()
            .map(|l| format!("{} ({:.2}x, {})", l.name, l.factor, l.coverage.label())),
    );
    items.extend(factors.iter().map(|f| format!("{f:.2}x anamorphic")));
    let refs: Vec<&str> = items.iter().map(|s| s.as_str()).collect();
    let choice = gtk::DropDown::from_strings(&refs);
    choice.set_selected(if lenses.is_empty() { 2 } else { 1 });
    let area = gtk::DropDown::from_strings(&["Shot full frame", "Shot Super 35 / APS-C"]);
    let all = gtk::CheckButton::with_label("Use this lens for every new clip in this project");
    all.set_active(true);
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 8);
    bx.append(&choice);
    bx.append(&area);
    bx.append(&all);
    dlg.set_extra_child(Some(&bx));
    dlg.add_responses(&[("skip", "Not now"), ("ok", "Use it")]);
    dlg.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    dlg.set_default_response(Some("ok"));
    let resp = dlg.choose_future(Some(&app.w().window)).await;
    if resp != "ok" {
        return None;
    }
    let footage = if area.selected() == 1 {
        Coverage::Super35
    } else {
        Coverage::FullFrame
    };
    let i = choice.selected() as usize;
    let d = if i == 0 {
        Desqueeze::default()
    } else if i <= lenses.len() {
        lenses[i - 1].to_desqueeze(footage)
    } else {
        Desqueeze {
            factor: factors[i - 1 - lenses.len()],
            lens_coverage: footage,
            footage_area: footage,
            ..Default::default()
        }
    };
    Some((d, all.is_active()))
}
