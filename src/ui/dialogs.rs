// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! File pickers, Export, Codecs, Preferences, About.

use super::App;
use crate::export::{plan_with, Disc, Options, Preset, Size, SoundFormat, FRAME_RATES};
use crate::project::TrackRef;
use adw::prelude::*;
use gst::prelude::*;
use gtk::{gio, glib};
use std::cell::Cell;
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
            "*.aac", "*.ogg", "*.opus", "*.webm", "*.avi", "*.m4v", "*.gif", "*.rw2", "*.dng",
            "*.arw", "*.cr2", "*.cr3", "*.nef", "*.raf", "*.orf", "*.pef", "*.bmp", "*.png",
            "*.jpg", "*.jpeg", "*.webp", "*.tif", "*.tiff",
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

#[derive(Clone, Copy, PartialEq)]
pub enum Folder {
    Music,
    Effects,
    Backgrounds,
}

/// Point Film at a folder of your own music, effects or backgrounds.
pub fn pick_folder(app: &Rc<App>, which: Folder) {
    let d = gtk::FileDialog::builder()
        .title(match which {
            Folder::Music => "Where is your music?",
            Folder::Effects => "Where are your sound effects?",
            Folder::Backgrounds => "Where are your backgrounds?",
        })
        .modal(true)
        .build();
    let a = app.clone();
    d.select_folder(Some(&app.w().window), gio::Cancellable::NONE, move |r| {
        let Some(p) = r.ok().and_then(|f| f.path()) else {
            return;
        };
        let v = Some(p.display().to_string());
        {
            let s = &mut a.state.borrow_mut().settings;
            match which {
                Folder::Music => s.music_dir = v,
                Folder::Effects => s.effects_dir = v,
                Folder::Backgrounds => s.backgrounds_dir = v,
            }
            s.save();
        }
        super::inspector::rebuild(&a);
        super::tools::rebuild(&a);
    });
}

pub fn pick_background(app: &Rc<App>, id: u64) {
    let d = gtk::FileDialog::builder()
        .title("What goes behind?")
        .modal(true)
        .filters(&filters(&[filter(
            "Pictures and videos",
            &[
                "*.png", "*.jpg", "*.jpeg", "*.webp", "*.mp4", "*.mov", "*.mkv", "*.webm",
            ],
        )]))
        .build();
    let a = app.clone();
    d.open(
        Some(&app.w().window),
        gio::Cancellable::NONE,
        move |r| match r.ok().and_then(|f| f.path()) {
            Some(p) => super::inspector::set_background(&a, id, p),
            None => super::inspector::rebuild(&a),
        },
    );
}

/// Pick one file and hand its path on.
pub fn pick_file(
    app: &Rc<App>,
    title: &str,
    kind: &str,
    patterns: &[&str],
    f: impl Fn(PathBuf) + 'static,
) {
    let d = gtk::FileDialog::builder()
        .title(title)
        .modal(true)
        .filters(&filters(&[filter(kind, patterns)]))
        .build();
    d.open(Some(&app.w().window), gio::Cancellable::NONE, move |r| {
        if let Some(p) = r.ok().and_then(|f| f.path()) {
            f(p);
        }
    });
}

pub fn save_srt(app: &Rc<App>) {
    let d = gtk::FileDialog::builder()
        .title("Save captions")
        .modal(true)
        .initial_name(format!("{}.srt", film_name(app)))
        .build();
    if let Some(f) = start_dir(app) {
        d.set_initial_folder(Some(&f));
    }
    let a = app.clone();
    d.save(Some(&app.w().window), gio::Cancellable::NONE, move |r| {
        let Some(p) = r.ok().and_then(|f| f.path()) else {
            return;
        };
        let text = crate::captions::to_srt(&a.state.borrow().project.captions);
        match std::fs::write(&p, text) {
            Ok(()) => a.toast(&format!("Saved {}", p.display())),
            Err(e) => a.toast(&format!("Couldn't save: {e}")),
        }
    });
}

/// Phosphor Mic: is it here, and if not, which package suits this machine.
pub fn phosphor_mic(app: &Rc<App>) {
    const ID: &str = "io.github.the_cate_tech.PhosphorMic";
    const PAGE: &str = "https://github.com/The-Cate-Tech/phosphor-mic/releases";
    let entry = || {
        gio::AppInfo::all()
            .into_iter()
            .find(|i| i.id().is_some_and(|x| x == format!("{ID}.desktop")))
    };
    let here = crate::engines::which("phosphor-mic").is_some() || entry().is_some();
    if here {
        let d = adw::AlertDialog::new(
            Some("Phosphor Mic is installed"),
            Some(
                "Open Phosphor Mic, tune your voice there and leave it running. It adds a cleaned-up \
                 microphone to your system: make it the default input in your sound settings, and Film's \
                 Narration and Dub buttons will record through it.\n\nIt cleans new recordings, not ones \
                 already on the timeline.",
            ),
        );
        d.add_responses(&[("close", "Close"), ("open", "Open Phosphor Mic")]);
        d.set_response_appearance("open", adw::ResponseAppearance::Suggested);
        let a = app.clone();
        d.connect_response(Some("open"), move |_, _| {
            let ok = entry()
                .map(|i| i.launch(&[], None::<&gio::AppLaunchContext>).is_ok())
                .unwrap_or(false)
                || crate::engines::which("phosphor-mic")
                    .is_some_and(|p| std::process::Command::new(p).spawn().is_ok());
            if !ok {
                a.toast("Couldn't open Phosphor Mic. Start it from your apps list.");
            }
        });
        d.present(Some(&app.w().window));
        return;
    }
    let (mine, why) = if std::path::Path::new("/.flatpak-info").exists() {
        ("Flatpak", "to match how you installed Film")
    } else if std::env::var_os("APPIMAGE").is_some() {
        ("AppImage", "to match how you installed Film")
    } else {
        match crate::codecs::detect_distro() {
            crate::codecs::Distro::Rhel
            | crate::codecs::Distro::RhelLike
            | crate::codecs::Distro::Fedora => ("RPM", "which is what we recommend on your system"),
            _ => ("AppImage", "which runs on your system as it is"),
        }
    };
    let d = adw::AlertDialog::new(
        Some("Get Phosphor Mic"),
        Some(&format!(
            "Phosphor Mic is a free app that takes pops, hiss and room echo out of your microphone while \
             you record. It isn't installed yet.\n\nPick the {mine} on its download page, {why}; if that \
             kind isn't there yet, the AppImage works everywhere. Phosphor apps are built first for Rocky \
             Linux and RHEL 10 and newer. Debian and Arch come second.\n\nThis opens the page in your web \
             browser. Film itself never goes online."
        )),
    );
    d.add_responses(&[("close", "Not now"), ("open", "Open the download page")]);
    d.set_response_appearance("open", adw::ResponseAppearance::Suggested);
    let a = app.clone();
    d.connect_response(Some("open"), move |_, _| {
        gtk::UriLauncher::new(PAGE).launch(Some(&a.w().window), gio::Cancellable::NONE, |_| {});
    });
    d.present(Some(&app.w().window));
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
    save_project_then(app, || {});
}

fn save_project_then(app: &Rc<App>, then: impl Fn() + 'static) {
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
            then();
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
        "{} · covers {} · trims {:.0}% corners",
        crate::desqueeze::times(d.factor),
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

// ------------------------------------------------------ desqueeze a folder

/// Pick a folder of anamorphic clips and desqueeze them all.
pub fn desqueeze_folder(app: &Rc<App>) {
    let d = gtk::FileDialog::builder()
        .title("Which folder are the squeezed clips in?")
        .modal(true)
        .build();
    let a = app.clone();
    d.select_folder(Some(&app.w().window), gio::Cancellable::NONE, move |r| {
        let Some(dir) = r.ok().and_then(|f| f.path()) else {
            return;
        };
        let files = crate::batch::videos_in(&dir);
        if files.is_empty() {
            a.toast("No videos in that folder");
            return;
        }
        ask_desqueeze(&a, dir, files);
    });
}

fn ask_desqueeze(app: &Rc<App>, dir: PathBuf, files: Vec<PathBuf>) {
    use crate::desqueeze::{Choice, Coverage};
    let n = files.len();
    let s = if n == 1 { "" } else { "s" };
    let dlg = adw::AlertDialog::new(
        Some(&format!("Desqueeze {n} clip{s}")),
        Some(
            "Each clip is saved again at its real, wide shape. Your own files are not changed: \
             the new ones go into a \u{201c}Desqueezed\u{201d} folder beside them.",
        ),
    );
    let choices: Vec<Choice> = crate::desqueeze::choices(&app.state.borrow().settings.lenses)
        .into_iter()
        .filter(|c| *c != Choice::Off)
        .collect();
    let labels: Vec<String> = choices.iter().map(|c| c.label()).collect();
    let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
    let lens = gtk::DropDown::from_strings(&refs);
    let area = gtk::DropDown::from_strings(&["Full frame", "Super 35 / APS-C crop"]);
    area.set_tooltip_text(Some(
        "How the camera was set when you filmed. A Super 35 lens on a full-frame picture is trimmed to the part the lens covers.",
    ));
    let cams: Vec<&str> = crate::camera::Camera::ALL
        .iter()
        .map(|c| c.label())
        .collect();
    let cam = gtk::DropDown::from_strings(&cams);
    let fmts: Vec<&str> = crate::batch::FORMATS.iter().map(|f| f.0).collect();
    let fmt = gtk::DropDown::from_strings(&fmts);
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 8);
    bx.append(&super::inspector::labelled("Lens", &lens));
    bx.append(&super::inspector::labelled("Camera set to", &area));
    bx.append(&super::inspector::labelled("Filmed in", &cam));
    bx.append(&super::inspector::labelled("Save as", &fmt));
    dlg.set_extra_child(Some(&bx));
    dlg.add_responses(&[("cancel", "Cancel"), ("go", "Desqueeze")]);
    dlg.set_response_appearance("go", adw::ResponseAppearance::Suggested);
    let a = app.clone();
    dlg.connect_response(None, move |_, r| {
        if r != "go" {
            return;
        }
        let mut d = crate::desqueeze::Desqueeze {
            footage_area: if area.selected() == 1 {
                Coverage::Super35
            } else {
                Coverage::FullFrame
            },
            ..Default::default()
        };
        if let Some(c) = choices.get(lens.selected() as usize) {
            c.apply(&mut d);
        }
        let camera = crate::camera::Camera::ALL[(cam.selected() as usize).min(3)];
        let preset = crate::batch::FORMATS[(fmt.selected() as usize).min(1)].1;
        run_desqueeze(&a, dir.clone(), files.clone(), d, camera, preset);
    });
    dlg.present(Some(&app.w().window));
}

fn run_desqueeze(
    app: &Rc<App>,
    dir: PathBuf,
    files: Vec<PathBuf>,
    lens: crate::desqueeze::Desqueeze,
    camera: crate::camera::Camera,
    preset: Preset,
) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    /// (clip number, its name, how far along it is, problems, finished)
    type Seen = (usize, String, f64, Vec<String>, bool);
    app.pause();
    let n = files.len();
    let out_dir = dir.join(crate::batch::OUT_DIR);
    let seen: Arc<Mutex<Seen>> = Default::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let gpu = app.engine.borrow().gpu_grade;
    {
        let (seen, cancel, out_dir) = (seen.clone(), cancel.clone(), out_dir.clone());
        std::thread::spawn(move || {
            for (i, f) in files.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let name = f
                    .file_name()
                    .map(|x| x.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if let Ok(mut s) = seen.lock() {
                    (s.0, s.1, s.2) = (i, name.clone(), 0.0);
                }
                let sn = seen.clone();
                let r =
                    crate::batch::run_one(f, &lens, camera, preset, &out_dir, gpu, &cancel, |p| {
                        if let Ok(mut s) = sn.lock() {
                            s.2 = p;
                        }
                    });
                if let Err(e) = r {
                    if e != "stopped" {
                        if let Ok(mut s) = seen.lock() {
                            s.3.push(format!("{name}: {e}"));
                        }
                    }
                }
            }
            if let Ok(mut s) = seen.lock() {
                s.4 = true;
            }
        });
    }
    let dlg = adw::AlertDialog::new(Some("Desqueezing…"), None);
    let bar = gtk::ProgressBar::new();
    bar.set_show_text(true);
    dlg.set_extra_child(Some(&bar));
    dlg.add_responses(&[("stop", "Stop")]);
    let c = cancel.clone();
    dlg.connect_response(None, move |_, _| c.store(true, Ordering::Relaxed));
    dlg.present(Some(&app.w().window));
    let a = app.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
        let (i, name, frac, problems, finished) = match seen.lock() {
            Ok(s) => s.clone(),
            Err(_) => return glib::ControlFlow::Break,
        };
        if !finished {
            bar.set_fraction(((i as f64 + frac) / n as f64).clamp(0.0, 1.0));
            bar.set_text(Some(&format!("{} of {n}: {name}", i + 1)));
            return glib::ControlFlow::Continue;
        }
        dlg.force_close();
        let stopped = cancel.load(Ordering::Relaxed);
        let made = if stopped { i } else { n } - problems.len().min(n);
        let s = if made == 1 { "" } else { "s" };
        let mut body = format!("{made} clip{s} saved in\n{}", out_dir.display());
        if stopped {
            body.push_str("\n\nStopped before the rest. Run it again to carry on: finished clips get a new name, nothing is replaced.");
        }
        if !problems.is_empty() {
            body.push_str("\n\nThese could not be done:\n");
            body.push_str(&problems.join("\n"));
        }
        let done = adw::AlertDialog::new(Some("Desqueezed"), Some(&body));
        done.add_responses(&[("ok", "OK"), ("open", "Show the folder")]);
        let dir = out_dir.clone();
        done.connect_response(None, move |_, r| {
            if r == "open" {
                let f = gio::File::for_path(&dir);
                gtk::FileLauncher::new(Some(&f)).launch(
                    gtk::Window::NONE,
                    gio::Cancellable::NONE,
                    |_| {},
                );
            }
        });
        done.present(Some(&a.w().window));
        glib::ControlFlow::Break
    });
}

// ---------------------------------------------------------------- export

/// (menu name, what it's for). Same order as `preset_of`.
const PRESETS: &[(&str, &str)] = &[
    (
        "YouTube, X and most things (MP4)",
        "H.264 with AAC sound. Plays on phones, browsers, TVs and every site.",
    ),
    (
        "Jellyfin / streaming, best quality (HEVC)",
        "High quality, smaller files. For Jellyfin and modern TVs.",
    ),
    (
        "Jellyfin / streaming, plays anywhere (H.264)",
        "Bigger files that also play on older TVs.",
    ),
    (
        "Blu-ray player ready",
        "1080p H.264, AC-3 sound, up to 40 Mbit/s. Plays on Blu-ray players once authored.",
    ),
    (
        "Blu-ray archive (fill the disc)",
        "Full resolution HEVC 10-bit, sized to just fit the disc as a data disc.",
    ),
    (
        "AVI (older software)",
        "H.264 in an .avi, for programs that insist on it.",
    ),
    (
        "Short GIF",
        "A silent loop up to 20 seconds. Highlight a moment on the timeline first.",
    ),
    ("Sound only", "Just the mixed sound, no picture."),
];

const SOUNDS: &[(&str, SoundFormat)] = &[
    ("WAV (perfect copy)", SoundFormat::Wav),
    ("FLAC (perfect, smaller)", SoundFormat::Flac),
    ("MP3 (plays anywhere)", SoundFormat::Mp3),
    ("M4A", SoundFormat::M4a),
    ("Opus (small, free)", SoundFormat::Opus),
];

fn preset_of(i: u32, disc: u32, sound: u32) -> Preset {
    let disc = [Disc::Bd25, Disc::Bd50, Disc::Bd100][disc.min(2) as usize];
    match i {
        0 => Preset::Web,
        1 => Preset::Jellyfin { hevc: true },
        2 => Preset::Jellyfin { hevc: false },
        3 => Preset::BluRayPlayer { disc },
        4 => Preset::BluRayArchive { disc },
        5 => Preset::Avi,
        6 => Preset::Gif,
        _ => Preset::Sound {
            format: SOUNDS[sound.min(4) as usize].1,
        },
    }
}

/// The part of an export window a running job reports to.
#[derive(Clone)]
pub struct ExportUi {
    progress: gtk::ProgressBar,
    dialog: adw::Dialog,
    go: gtk::Button,
    cancel: gtk::Button,
}

pub fn export(app: &Rc<App>) {
    export_range(app, false)
}

pub fn export_range(app: &Rc<App>, only_selection: bool) {
    let dur = app.state.borrow().project.duration();
    if dur <= 0.0 {
        app.toast("Add something to the timeline first");
        return;
    }
    let dlg = adw::Dialog::builder()
        .title("Silver Screen Export")
        .content_width(580)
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
    let sound = gtk::DropDown::from_strings(&SOUNDS.iter().map(|s| s.0).collect::<Vec<_>>());
    let (cw, ch, film_fps) = {
        let s = app.state.borrow();
        let c = &s.project.canvas;
        (c.width, c.height, c.fps())
    };
    let mut size_items: Vec<String> = Size::ALL
        .iter()
        .map(|s| {
            let (w, h) = s.frame(cw, ch);
            format!("{}  ·  {w}×{h}", s.label())
        })
        .collect();
    size_items.push(format!("Same as the film  ·  {cw}×{ch}"));
    let size =
        gtk::DropDown::from_strings(&size_items.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    size.set_selected(2);
    let mut rate_items = vec![format!("Same as your footage ({})", nice_fps(film_fps))];
    rate_items.extend(FRAME_RATES.iter().map(|r| r.0.to_string()));
    let rate =
        gtk::DropDown::from_strings(&rate_items.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    // Extra sizes made in the same go.
    let also = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let also_b: Vec<(Size, gtk::ToggleButton)> = [Size::P480, Size::P720, Size::P1080, Size::K4]
        .into_iter()
        .map(|s| {
            let b = gtk::ToggleButton::with_label(s.id());
            also.append(&b);
            (s, b)
        })
        .collect();
    let small_switch = |tip: &str| {
        let s = gtk::Switch::new();
        s.set_valign(gtk::Align::Center);
        s.set_tooltip_text(Some(tip));
        s
    };
    let sel = app.state.borrow().selection.map(|s| (s.lo(), s.hi()));
    let part = small_switch("Leave the rest of the timeline out of this file");
    part.set_active(only_selection && sel.is_some());
    let part_row = super::inspector_labelled(
        &sel.map(|(a, b)| format!("Only the highlighted part ({:.1} s)", b - a))
            .unwrap_or_default(),
        &part,
    );
    part_row.set_visible(sel.is_some());
    let has_caps = !app.state.borrow().project.captions.is_empty();
    let srt = small_switch("Sites like YouTube can take captions as a separate file");
    let srt_row = super::inspector_labelled("Also save the captions as a .srt file", &srt);
    let squeeze = crate::anamorphic::uniform_squeeze(&app.state.borrow().project);
    let keep = small_switch(
        "Stores the squeezed frames untouched with an aspect flag; Jellyfin, mpv and VLC stretch them on playback. \
         Sharper and smaller. Not for Blu-ray player discs, and websites ignore the flag.",
    );
    let keep_row =
        super::inspector_labelled("Keep recorded pixels (anamorphic flag, no resize)", &keep);
    let desc = gtk::Label::new(None);
    let summary = gtk::Label::new(None);
    for l in [&desc, &summary] {
        l.set_wrap(true);
        l.set_xalign(0.0);
    }
    desc.add_css_class("dim-label");
    summary.set_selectable(true);
    summary.set_can_focus(false);
    let progress = gtk::ProgressBar::new();
    progress.set_show_text(true);
    progress.set_visible(false);
    let go = gtk::Button::with_label("Choose where to save…");
    go.add_css_class("suggested-action");
    go.add_css_class("pill");
    let cancel = gtk::Button::with_label("Stop exporting");
    cancel.add_css_class("pill");
    cancel.set_visible(false);
    bx.append(&super::inspector_labelled("What for", &preset));
    bx.append(&desc);
    let disc_row = super::inspector_labelled("Disc", &disc);
    let sound_row = super::inspector_labelled("Kind", &sound);
    let size_row = super::inspector_labelled("Size", &size);
    let rate_row = super::inspector_labelled("Frames a second", &rate);
    let also_row = super::inspector_labelled("Also make it in", &also);
    for r in [
        &disc_row, &sound_row, &size_row, &rate_row, &also_row, &part_row, &srt_row, &keep_row,
    ] {
        bx.append(r);
    }
    bx.append(&summary);
    // Always in sight, however small the window is.
    let foot = gtk::Box::new(gtk::Orientation::Vertical, 8);
    foot.set_margin_top(8);
    foot.set_margin_bottom(14);
    foot.set_margin_start(18);
    foot.set_margin_end(18);
    foot.append(&progress);
    foot.append(&go);
    foot.append(&cancel);
    tv.add_bottom_bar(&foot);
    let sc = gtk::ScrolledWindow::builder()
        .child(&bx)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .build();
    tv.set_content(Some(&sc));
    dlg.set_child(Some(&tv));

    // Everything the window says, as options (the first is the main file).
    let read = {
        let (preset, disc, sound, size, rate, srt, keep) = (
            preset.clone(),
            disc.clone(),
            sound.clone(),
            size.clone(),
            rate.clone(),
            srt.clone(),
            keep.clone(),
        );
        let also_b = also_b.clone();
        Rc::new(move || -> Vec<Options> {
            let i = preset.selected();
            let sized = matches!(i, 0 | 1 | 2 | 4 | 5);
            let main = Options {
                preset: preset_of(i, disc.selected(), sound.selected()),
                size: if sized {
                    Size::ALL.get(size.selected() as usize).copied()
                } else {
                    None
                },
                fps: match rate.selected() {
                    0 => None,
                    n => FRAME_RATES.get(n as usize - 1).map(|r| r.1),
                }
                .filter(|_| i < 6),
                keep_pixels: keep.is_active() && matches!(i, 1 | 2 | 4),
                srt: srt.is_active() && has_caps && i != 6,
            };
            let mut v = vec![main.clone()];
            if matches!(i, 0..=2 | 5) {
                for (s, b) in &also_b {
                    if b.is_active() && main.size != Some(*s) {
                        v.push(Options {
                            size: Some(*s),
                            srt: false,
                            ..main.clone()
                        });
                    }
                }
            }
            v
        })
    };
    let film = {
        let (app, part) = (app.clone(), part.clone());
        Rc::new(move || {
            let s = app.state.borrow();
            match sel {
                Some((a, b)) if part.is_active() => crate::edit::only_range(&s.project, a, b),
                _ => s.project.clone(),
            }
        })
    };
    let update = {
        let (read, film) = (read.clone(), film.clone());
        let (preset, desc, summary, go) =
            (preset.clone(), desc.clone(), summary.clone(), go.clone());
        let also_b = also_b.clone();
        Rc::new(move || {
            let i = preset.selected();
            desc.set_text(PRESETS[i as usize].1);
            disc_row.set_visible(matches!(i, 3 | 4));
            sound_row.set_visible(i == 7);
            size_row.set_visible(matches!(i, 0 | 1 | 2 | 4 | 5));
            also_row.set_visible(matches!(i, 0..=2 | 5));
            rate_row.set_visible(i < 6);
            keep_row.set_visible(squeeze.is_some() && matches!(i, 1 | 2 | 4));
            srt_row.set_visible(has_caps && i != 6);
            let p = film();
            let all = read();
            for (s, b) in &also_b {
                b.set_sensitive(all[0].size != Some(*s));
            }
            match plan_with(&all[0], &p, &crate::codecs::available_factories()) {
                Ok(plan) => {
                    summary.set_text(&describe(&plan, &p));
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
    for d in [&preset, &disc, &sound, &size, &rate] {
        let u = update.clone();
        d.connect_selected_notify(move |_| u());
    }
    for s in [&part, &keep, &srt] {
        let u = update.clone();
        s.connect_active_notify(move |_| u());
    }

    let ui = ExportUi {
        progress,
        dialog: dlg.clone(),
        go: go.clone(),
        cancel: cancel.clone(),
    };
    let a = app.clone();
    cancel.connect_clicked(move |_| cancel_export(&a));
    let a = app.clone();
    go.connect_clicked(move |_| {
        let jobs = read();
        let p = film();
        let ext = plan_with(&jobs[0], &p, &crate::codecs::available_factories())
            .map(|pl| pl.extension)
            .unwrap_or("mp4");
        let fd = gtk::FileDialog::builder()
            .title("Export to")
            .modal(true)
            .initial_name(format!("{}.{ext}", film_name(&a)))
            .build();
        let folder = a
            .state
            .borrow()
            .settings
            .last_export_dir
            .clone()
            .map(gio::File::for_path)
            .or_else(|| {
                dirs::video_dir()
                    .filter(|d| d.is_dir())
                    .or_else(dirs::home_dir)
                    .map(gio::File::for_path)
            });
        fd.set_initial_folder(folder.as_ref());
        let (a2, ui) = (a.clone(), ui.clone());
        fd.save(Some(&a.w().window), gio::Cancellable::NONE, move |res| {
            let Some(path) = res.ok().and_then(|f| f.path()) else {
                return;
            };
            a2.state.borrow_mut().settings.last_export_dir =
                path.parent().map(|d| d.display().to_string());
            // Several sizes: "film.mp4", "film 720p.mp4", ...
            let list: Vec<(Options, PathBuf)> = jobs
                .iter()
                .enumerate()
                .map(|(i, o)| {
                    let p = match (i, o.size) {
                        (0, _) | (_, None) => path.clone(),
                        (_, Some(s)) => {
                            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                            let ext = path
                                .extension()
                                .map(|e| e.to_string_lossy().into_owned())
                                .unwrap_or(ext.into());
                            path.with_file_name(format!("{stem} {}.{ext}", s.id()))
                        }
                    };
                    (o.clone(), p)
                })
                .collect();
            if let Err(e) = start_jobs(&a2, Rc::new(p.clone()), list, Some(ui.clone())) {
                a2.toast(&e);
            }
        });
    });
    dlg.present(Some(&app.w().window));
}

pub fn film_name(app: &App) -> String {
    app.state
        .borrow()
        .path
        .as_ref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "My film".into())
}

pub fn nice_fps(f: f64) -> String {
    let s = format!("{f:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The plan in plain words.
fn describe(plan: &crate::export::Plan, p: &crate::project::Project) -> String {
    use crate::export::Codec;
    let dur = p.duration();
    let mut t = String::new();
    if !plan.is_sound_only() {
        let fps = plan
            .fps
            .map(|(n, d)| n as f64 / d as f64)
            .unwrap_or(p.canvas.fps());
        t.push_str(&format!(
            "{} × {} at {} frames a second",
            plan.width,
            plan.height,
            nice_fps(fps)
        ));
    }
    if plan.codec != Codec::None {
        t.push_str(&format!(
            "\n{} made by {}{}",
            if plan.codec == Codec::H264 {
                "H.264"
            } else {
                "HEVC 10-bit"
            },
            plan.video_factory,
            if plan.uses_gpu {
                " (graphics card)"
            } else {
                " (processor)"
            }
        ));
        if let Some(k) = plan.video_kbps {
            t.push_str(&format!(", {:.1} Mbit/s", k as f64 / 1000.0));
        }
    }
    if !plan.is_gif() {
        if !t.is_empty() {
            t.push('\n');
        }
        t.push_str(&match (plan.audio_factory.as_str(), plan.audio_kbps) {
            ("", _) => "Uncompressed sound".to_string(),
            (f, 0) => format!("Sound by {f}"),
            (f, k) => format!("Sound by {f} at {k} kbit/s"),
        });
    }
    t.push_str(&format!(" · .{} · {}", plan.extension, super::fmt_dur(dur)));
    if let Some(b) = plan.estimated_bytes {
        t.push_str(&format!(" · about {:.1} GB", b / 1e9));
    }
    for n in &plan.notes {
        t.push_str(&format!("\n• {n}"));
    }
    t
}

/// Export the whole film (command bus).
pub fn start_exports(
    app: &Rc<App>,
    jobs: Vec<(Options, PathBuf)>,
    ui: Option<ExportUi>,
) -> Result<(), String> {
    let p = Rc::new(app.state.borrow().project.clone());
    start_jobs(app, p, jobs, ui)
}

pub fn cancel_export(app: &Rc<App>) {
    app.export_cancel.set(true);
}

/// Make the files one after another.
fn start_jobs(
    app: &Rc<App>,
    film: Rc<crate::project::Project>,
    mut jobs: Vec<(Options, PathBuf)>,
    ui: Option<ExportUi>,
) -> Result<(), String> {
    if app.export_job.borrow().is_some() {
        return Err("An export is already running".into());
    }
    if jobs.is_empty() {
        return Ok(());
    }
    let (options, path) = jobs.remove(0);
    let plan = plan_with(&options, &film, &crate::codecs::available_factories())?;
    let path = if path.extension().is_none() {
        path.with_extension(plan.extension)
    } else {
        path
    };
    app.pause();
    let gpu = app.engine.borrow().gpu_grade;
    let eng = crate::timeline::render(&film, &plan, &path, gpu)?;
    if eng.pipeline.set_state(gst::State::Playing).is_err() {
        let why = eng
            .pipeline
            .bus()
            .and_then(|b| b.pop_filtered(&[gst::MessageType::Error]))
            .map(|m| match m.view() {
                gst::MessageView::Error(e) => e.error().to_string(),
                _ => String::new(),
            })
            .unwrap_or_default();
        eng.discard();
        return Err(format!("The export didn't start. {why}"));
    }
    let bus = eng.pipeline.bus().ok_or("no bus")?;
    *app.export_job.borrow_mut() = Some(eng);
    app.export_cancel.set(false);
    if let Some(u) = &ui {
        u.progress.set_visible(true);
        u.progress.set_fraction(0.0);
        u.go.set_visible(false);
        u.cancel.set_visible(true);
    }
    let started = std::time::Instant::now();
    let total = film.duration().max(0.001);
    let app = app.clone();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // One small poll instead of a bus watch: it can't outlive the job.
    glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
        let mut end: Option<Result<(), String>> = None;
        while let Some(m) = bus.pop_filtered(&[gst::MessageType::Eos, gst::MessageType::Error]) {
            match m.view() {
                gst::MessageView::Eos(_) => end = Some(Ok(())),
                gst::MessageView::Error(e) => {
                    eprintln!("phosphor-film export: {:?}", e.debug());
                    end = Some(Err(e.error().to_string()));
                }
                _ => {}
            }
            if end.is_some() {
                break;
            }
        }
        if app.export_cancel.get() && end.is_none() {
            end = Some(Err(String::new()));
        }
        let Some(end) = end else {
            let f = app
                .export_job
                .borrow()
                .as_ref()
                .and_then(|e| e.position())
                .map(|p| (p / total).clamp(0.0, 1.0));
            if let Some(f) = f {
                app.w().window.set_title(Some(&format!(
                    "Exporting {:.0}% · Phosphor Film",
                    f * 100.0
                )));
                if let Some(u) = &ui {
                    u.progress.set_fraction(f);
                    let left = if f > 0.02 {
                        let s = started.elapsed().as_secs_f64() * (1.0 - f) / f;
                        format!(" · about {} left", super::fmt_dur(s))
                    } else {
                        String::new()
                    };
                    u.progress
                        .set_text(Some(&format!("{name}: {:.0}%{left}", f * 100.0)));
                }
            }
            return glib::ControlFlow::Continue;
        };
        app.w().window.set_title(Some("Phosphor Film"));
        let job = app.export_job.borrow_mut().take();
        let end = match (end, job) {
            (Ok(()), Some(e)) => e.finish(),
            (Err(m), Some(e)) => {
                e.discard();
                Err(m)
            }
            (r, None) => r,
        };
        let reset = |ui: &Option<ExportUi>| {
            if let Some(u) = ui {
                u.progress.set_visible(false);
                u.go.set_visible(true);
                u.cancel.set_visible(false);
            }
        };
        match end {
            Ok(()) => {
                if options.srt {
                    let f = path.with_extension("srt");
                    if let Err(e) = std::fs::write(&f, crate::captions::to_srt(&film.captions)) {
                        app.toast(&format!("Couldn't write the captions: {e}"));
                    }
                }
                if jobs.is_empty() {
                    done_toast(&app, &path, started.elapsed().as_secs_f64());
                    if let Some(u) = &ui {
                        u.dialog.close();
                    }
                } else if let Err(e) =
                    start_jobs(&app, film.clone(), std::mem::take(&mut jobs), ui.clone())
                {
                    reset(&ui);
                    app.toast(&e);
                }
            }
            Err(m) => {
                reset(&ui);
                app.toast(&if m.is_empty() {
                    "Export stopped. Nothing was left behind.".to_string()
                } else {
                    format!("Export failed: {m}")
                });
            }
        }
        glib::ControlFlow::Break
    });
    Ok(())
}

fn done_toast(app: &Rc<App>, path: &std::path::Path, secs: f64) {
    let t = adw::Toast::new(&format!(
        "{} is ready ({})",
        path.file_name().unwrap_or_default().to_string_lossy(),
        super::fmt_dur(secs)
    ));
    t.set_timeout(0);
    t.set_button_label(Some("Watch it"));
    let (a, p) = (app.clone(), path.to_path_buf());
    t.connect_button_clicked(move |_| {
        gtk::FileLauncher::new(Some(&gio::File::for_path(&p))).launch(
            Some(&a.w().window),
            gio::Cancellable::NONE,
            {
                let a = a.clone();
                move |r| {
                    if r.is_err() {
                        a.toast("No app on this system opens that kind of file");
                    }
                }
            },
        );
    });
    app.w().toasts.add_toast(t);
}

/// Closing or replacing a film with changes in it: save first?
pub fn guard_unsaved(app: &Rc<App>, then: impl Fn() + 'static) {
    if !app.state.borrow().dirty || app.state.borrow().project.duration() <= 0.0 {
        then();
        return;
    }
    let d = adw::AlertDialog::new(
        Some("Save your film first?"),
        Some("There are changes that haven't been saved."),
    );
    d.add_responses(&[
        ("cancel", "Go back"),
        ("drop", "Don't save"),
        ("save", "Save"),
    ]);
    d.set_response_appearance("drop", adw::ResponseAppearance::Destructive);
    d.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("save"));
    d.set_close_response("cancel");
    let a = app.clone();
    let then = Rc::new(then);
    d.connect_response(None, move |_, r| match r {
        "drop" => then(),
        "save" => {
            let path = a.state.borrow().path.clone();
            match path {
                Some(p) => {
                    a.save_to(&p);
                    if !a.state.borrow().dirty {
                        then();
                    }
                }
                None => {
                    let (a2, then) = (a.clone(), then.clone());
                    save_project_then(&a, move || {
                        if !a2.state.borrow().dirty {
                            then();
                        }
                    });
                }
            }
        }
        _ => {}
    });
    d.present(Some(&app.w().window));
}

/// Offer back a film from a session that ended without closing.
pub fn offer_recovery(app: &Rc<App>, r: crate::autosave::Recovered) {
    let d = adw::AlertDialog::new(
        Some("Bring back your film?"),
        Some(&format!(
            "Phosphor Film closed unexpectedly while “{}” had unsaved changes.",
            r.name()
        )),
    );
    d.add_responses(&[("drop", "Throw it away"), ("yes", "Bring it back")]);
    d.set_response_appearance("yes", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("yes"));
    // Closing the question some other way keeps the copy for next time.
    d.set_close_response("later");
    let a = app.clone();
    d.connect_response(None, move |_, x| match x {
        "yes" => {
            a.load_project(r.project.clone(), r.path.clone(), true);
            r.forget();
        }
        "drop" => r.forget(),
        _ => {}
    });
    d.present(Some(&app.w().window));
}

// ---------------------------------------------------------------- codecs

/// Pick the card's maker (the one found is picked already) and get advice
/// for it on this distribution. Film shows commands; it never runs them.
fn graphics_card(app: &Rc<App>) -> adw::PreferencesGroup {
    use crate::gpu;
    let found = gpu::detect();
    let distro = crate::codecs::detect_distro();
    let group = adw::PreferencesGroup::new();
    group.set_title("Your graphics card");
    let names: Vec<&str> = gpu::MAKERS.iter().map(|m| m.label()).collect();
    let pick = adw::ComboRow::new();
    pick.set_title("Made by");
    pick.set_subtitle(if found.is_empty() {
        "Film found none it knows"
    } else {
        "Found by Film, which checks it at every start"
    });
    pick.set_model(Some(&gtk::StringList::new(&names)));
    let first = found.first().copied().unwrap_or(gpu::Maker::Other);
    let at = gpu::MAKERS.iter().position(|m| *m == first).unwrap_or(3);
    pick.set_selected(at as u32);
    group.add(&pick);

    let advice = adw::ActionRow::new();
    advice.set_subtitle_lines(0);
    group.add(&advice);
    let guide = gtk::Button::with_label("Open the guide");
    let copy = gtk::Button::with_label("Copy commands");
    for b in [&guide, &copy] {
        b.set_valign(gtk::Align::Center);
        b.set_visible(false);
        advice.add_suffix(b);
    }
    let cmds = gtk::Label::new(None);
    cmds.set_selectable(true);
    cmds.set_wrap(true);
    cmds.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    cmds.set_xalign(0.0);
    cmds.add_css_class("phosphor-readout");
    cmds.add_css_class("card");
    cmds.set_margin_top(8);
    // Room inside the card, around the text.
    cmds.add_css_class("pf-commands");
    cmds.set_visible(false);
    group.add(&cmds);

    let page_url: Rc<Cell<Option<&'static str>>> = Rc::default();
    let u = page_url.clone();
    let a = app.clone();
    guide.connect_clicked(move |_| {
        if let Some(u) = u.get() {
            gtk::UriLauncher::new(u).launch(Some(&a.w().window), gio::Cancellable::NONE, |_| {});
        }
    });
    let c = cmds.clone();
    copy.connect_clicked(move |b| b.clipboard().set_text(&c.text()));

    let latest: Rc<Cell<u32>> = Rc::default();
    let show = move |maker: gpu::Maker| {
        advice.set_title("Checking…");
        advice.set_subtitle("");
        for w in [
            guide.upcast_ref::<gtk::Widget>(),
            copy.upcast_ref(),
            cmds.upcast_ref(),
        ] {
            w.set_visible(false);
        }
        let (advice, guide, copy, cmds) =
            (advice.clone(), guide.clone(), copy.clone(), cmds.clone());
        let page_url = page_url.clone();
        // The latest choice wins if someone switches while this one checks.
        let turn = latest.get() + 1;
        latest.set(turn);
        let latest = latest.clone();
        glib::spawn_future_local(async move {
            let s = gio::spawn_blocking(move || gpu::state(maker))
                .await
                .unwrap_or_default();
            if latest.get() != turn {
                return;
            }
            let got = gpu::advise(maker, distro, s);
            advice.set_title(got.title);
            let mut text = got.text;
            if !got.commands.is_empty() {
                text.push_str(" To add it, paste these into a terminal, then start Film again.");
            }
            advice.set_subtitle(&glib::markup_escape_text(&text));
            page_url.set(got.guide);
            guide.set_visible(got.guide.is_some());
            cmds.set_text(&got.commands.join("\n"));
            cmds.set_visible(!got.commands.is_empty());
            copy.set_visible(!got.commands.is_empty());
        });
    };
    show(first);
    pick.connect_selected_notify(move |r| {
        if let Some(m) = gpu::MAKERS.get(r.selected() as usize) {
            show(*m);
        }
    });
    group
}

/// At every start: is the card still fully used, and are the codecs there?
/// Something new opens the window (a driver can break with any system
/// update). Something you already saw is a short message. Fine is silent.
pub fn check_computer(app: &Rc<App>) {
    let a = app.clone();
    glib::spawn_future_local(async move {
        let found = gio::spawn_blocking(crate::gpu::problems)
            .await
            .unwrap_or_default();
        let now = found.join("; ");
        let news = a.state.borrow().settings.last_check != now;
        // Never on top of a question that's open. What couldn't be shown
        // isn't marked as seen, so it comes up at the next start.
        let free = a.w().window.visible_dialog().is_none();
        if news && (found.is_empty() || free) {
            let mut s = a.state.borrow_mut();
            s.settings.last_check = now.clone();
            s.settings.save();
        }
        if found.is_empty() {
            return;
        }
        if news && free {
            codecs(&a);
        } else {
            a.toast_codecs(&now);
        }
    });
}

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
    page.add(&graphics_card(app));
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
            "pf-ok-symbolic"
        } else if st.need.essential {
            "pf-warning-symbolic"
        } else {
            "pf-remove-symbolic"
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
    r.set_subtitle(&match crate::codecs::gpu_decoder("h265") {
        Some(maker) => format!(
            "On the graphics card ({maker}). 4:2:2 mostly stays on the CPU: only NVIDIA's RTX 50 series and some Intel graphics can."
        ),
        None => "On the CPU: no graphics card decoder found.".into(),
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
    dec.set_title("Use the graphics card to decode");
    dec.set_active(app.state.borrow().settings.gpu_decode);
    let a = app.clone();
    dec.connect_active_notify(move |r| {
        a.state.borrow_mut().settings.gpu_decode = r.is_active();
        crate::codecs::set_gpu_decode(r.is_active());
        a.rebuild_now();
    });
    look.add(&dec);
    let sc = adw::SwitchRow::new();
    sc.set_title("Smooth copies of heavy files");
    sc.set_subtitle(
        "6K and 10-bit 4:2:2 camera files are slow to play. Film makes a small copy to edit with. Exports always use your originals.",
    );
    sc.set_active(app.state.borrow().settings.smooth_copies);
    let a = app.clone();
    sc.connect_active_notify(move |r| {
        a.state.borrow_mut().settings.smooth_copies = r.is_active();
        a.rebuild_now();
    });
    look.add(&sc);
    let used = adw::ActionRow::new();
    used.set_title("Space the copies use");
    used.set_subtitle(&crate::proxy::human(crate::proxy::size_on_disk()));
    let clear = gtk::Button::with_label("Delete copies");
    clear.set_valign(gtk::Align::Center);
    clear.set_tooltip_text(Some(
        "Your own files are not touched. Copies are made again when a film needs them.",
    ));
    let (a, u) = (app.clone(), used.clone());
    clear.connect_clicked(move |_| {
        // The viewer lets go of the copies first.
        let was = std::mem::replace(&mut a.state.borrow_mut().settings.smooth_copies, false);
        a.rebuild_now();
        let freed = crate::proxy::clear();
        a.state.borrow_mut().settings.smooth_copies = was;
        a.state.borrow_mut().copies.skip.clear();
        u.set_subtitle(&crate::proxy::human(crate::proxy::size_on_disk()));
        a.toast(&format!("Freed {}", crate::proxy::human(freed)));
        a.schedule_rebuild();
    });
    used.add_suffix(&clear);
    look.add(&used);
    let auto = adw::SwitchRow::new();
    auto.set_title("Save my project by itself");
    auto.set_subtitle(
        "Every 15 seconds, once it has a name. Off: Film still keeps a copy in case it crashes.",
    );
    auto.set_active(app.state.borrow().settings.autosave);
    let a = app.clone();
    auto.connect_active_notify(move |r| {
        a.state.borrow_mut().settings.autosave = r.is_active();
    });
    look.add(&auto);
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
            "{} · {} · {}",
            crate::desqueeze::times(l.factor),
            l.coverage.label(),
            l.notes
        ));
        let del = gtk::Button::from_icon_name("pf-delete-symbolic");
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
    use crate::desqueeze::{choices, Choice, Coverage, Desqueeze};
    let dlg = adw::AlertDialog::new(
        Some("Shot with an anamorphic lens?"),
        Some(&format!(
            "\u{201c}{name}\u{201d} is {w}×{h} ({:.2}:1). That shape is usually anamorphic. \
             Pick the lens and Film will stretch it back. You can change it later on the clip.",
            w as f64 / h.max(1) as f64
        )),
    );
    let mine = app.state.borrow().settings.lenses.clone();
    let menu = choices(&mine);
    let items: Vec<String> = menu.iter().map(|c| c.label()).collect();
    let refs: Vec<&str> = items.iter().map(|s| s.as_str()).collect();
    let choice = gtk::DropDown::from_strings(&refs);
    // Your own lens if you've saved one, else plain 1.33x, the usual one.
    let usual = if mine.is_empty() {
        menu.iter().position(|c| *c == Choice::Factor(1.33))
    } else {
        Some(1)
    };
    choice.set_selected(usual.unwrap_or(0) as u32);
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
    let mut d = Desqueeze {
        lens_coverage: footage,
        footage_area: footage,
        ..Default::default()
    };
    if let Some(c) = menu.get(choice.selected() as usize) {
        c.apply(&mut d);
    }
    Some((d, all.is_active()))
}
