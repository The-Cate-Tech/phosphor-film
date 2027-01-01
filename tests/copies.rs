// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2027 Dennis Walter Godowsky
//! Smooth copies: a heavy file's stand-in has the same length, sound and
//! picture, and a film shown through it looks the same as from the original.

use phosphor_film::{edit, export, media, project, proxy, timeline};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

fn init() -> bool {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        phosphor_film::gstplugin::add_local_plugin_paths();
        gst::init().unwrap();
        ges::init().unwrap();
        phosphor_film::gstplugin::register().unwrap();
    });
    let have = |names: &[&str]| names.iter().any(|e| gst::ElementFactory::find(e).is_some());
    let ok = have(&["x264enc", "openh264enc"]) && have(&["avdec_h264", "openh264dec"]);
    if !ok {
        println!("SKIPPED: no H.264 encoder/decoder installed (see docs/CODECS.md)");
    }
    ok
}

fn launch(desc: &str) {
    use gst::prelude::*;
    let p = gst::parse::launch(desc).unwrap();
    p.set_state(gst::State::Playing).unwrap();
    for msg in p
        .bus()
        .unwrap()
        .iter_timed(gst::ClockTime::from_seconds(180))
    {
        match msg.view() {
            gst::MessageView::Eos(_) => break,
            gst::MessageView::Error(e) => panic!("{desc}: {}", e.error()),
            _ => {}
        }
    }
    p.set_state(gst::State::Null).unwrap();
}

/// A camera-like file: H.264 with sound in a MOV.
fn camera(dir: &Path, name: &str, w: u32, h: u32, sound: bool) -> PathBuf {
    let out = dir.join(name);
    let enc = if gst::ElementFactory::find("x264enc").is_some() {
        "x264enc speed-preset=ultrafast key-int-max=12"
    } else {
        "openh264enc"
    };
    let audio = if sound {
        "audiotestsrc num-buffers=94 samplesperbuffer=1024 ! audio/x-raw,rate=48000,channels=2 ! \
         audioconvert ! audio/x-raw,format=S24LE ! m."
    } else {
        ""
    };
    launch(&format!(
        "qtmux name=m ! filesink location={} \
         videotestsrc num-buffers=48 pattern=smpte ! video/x-raw,width={w},height={h},framerate=24/1 ! \
         videoconvert ! {enc} ! h264parse ! m. {audio}",
        out.display()
    ));
    out
}

fn clip(path: &Path) -> project::Clip {
    let info = media::probe(path).unwrap();
    let v = info.video.clone().unwrap();
    project::Clip {
        id: 0,
        kind: project::ClipKind::Media {
            path: path.display().to_string(),
            has_video: true,
            has_audio: info.audio_streams > 0,
            src_w: v.width,
            src_h: v.height,
            src_duration: info.duration,
        },
        start: 0.0,
        inpoint: 0.0,
        duration: info.duration,
        grade: Default::default(),
        desqueeze: Default::default(),
        volume: 1.0,
        muted: false,
        fx: Default::default(),
    }
}

#[test]
fn a_copy_stands_in_for_a_heavy_file() {
    if !init() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("copies");
    let cam = camera(dir.path(), "P1000001.MOV", 2560, 1440, true);
    let (progress, cancel) = (AtomicU32::new(0), AtomicBool::new(false));

    // Stopped part-way, nothing is left behind.
    cancel.store(true, Ordering::Relaxed);
    assert!(proxy::make_in(&cache, &cam, 2560, 1440, true, &progress, &cancel).is_err());
    assert!(proxy::ready_in(&cache, &cam, 2560, 1440).is_none());
    assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0);
    cancel.store(false, Ordering::Relaxed);

    let made = proxy::make_in(&cache, &cam, 2560, 1440, true, &progress, &cancel).unwrap();
    assert_eq!(progress.load(Ordering::Relaxed), 100);
    let (file, w, h) = proxy::ready_in(&cache, &cam, 2560, 1440).unwrap();
    assert_eq!((file.clone(), w, h), (made, 1920, 1080));
    let (orig, copy) = (media::probe(&cam).unwrap(), media::probe(&file).unwrap());
    let v = copy.video.clone().unwrap();
    assert_eq!((v.width, v.height), (1920, 1080));
    assert!(
        (orig.duration - copy.duration).abs() < 0.06,
        "{} {}",
        orig.duration,
        copy.duration
    );
    assert_eq!(copy.audio_streams, 1);
    assert_eq!(copy.audio_channels, 2);
    assert!((copy.pixel_aspect - 1.0).abs() < 0.01);
    // Much lighter than the pictures it stands for would be raw.
    assert!(std::fs::metadata(&file).unwrap().len() < 48 * 1920 * 1080);

    // The same film, from the original and through the copy: squeezed lens,
    // cropped, moved into the film a little.
    let mut p = project::Project::default();
    let mut c = clip(&cam);
    c.desqueeze.factor = 1.33;
    c.inpoint = 0.5;
    c.duration = 1.0;
    c.fx.crop = [0.1, 0.0, 0.0, 0.2];
    let g = c.desqueeze.geometry(2560, 1440);
    p.canvas = project::Canvas {
        width: 850,
        height: 360,
        fps_num: 24,
        fps_den: 1,
    };
    assert!((g.out_w as f64 / g.out_h as f64 - 850.0 / 360.0).abs() < 0.01);
    edit::add_clip(&mut p, project::TrackRef::Video, c, 0.0);
    let facs: Vec<String> = phosphor_film::codecs::available_factories();
    let plan = export::plan(
        export::Preset::Jellyfin { hevc: false },
        p.duration(),
        850,
        360,
        &facs,
    )
    .unwrap();
    let (a, b) = (dir.path().join("orig.mkv"), dir.path().join("copy.mkv"));
    timeline::render_blocking(&p, &plan, &a, false, |_| {}).unwrap();
    let copies = [(cam.display().to_string(), (file, w, h))]
        .into_iter()
        .collect();
    timeline::render_blocking_using(&p, &plan, &b, false, copies, |_| {}).unwrap();
    let (pa, pb) = (media::probe(&a).unwrap(), media::probe(&b).unwrap());
    assert!((pa.duration - pb.duration).abs() < 0.05);
    for t in [0.1, 0.5, 0.9] {
        let (fa, fb) = (
            media::frame_at(&a, t, 424).unwrap(),
            media::frame_at(&b, t, 424).unwrap(),
        );
        assert_eq!((fa.width, fa.height), (fb.width, fb.height));
        let diff: u64 = fa
            .rgb
            .iter()
            .zip(&fb.rgb)
            .map(|(x, y)| x.abs_diff(*y) as u64)
            .sum();
        let mean = diff as f64 / fa.rgb.len() as f64;
        assert!(mean < 4.0, "pictures differ at {t}s: {mean}");
    }
}

#[test]
fn a_silent_file_gets_a_copy_too() {
    if !init() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("copies");
    let cam = camera(dir.path(), "silent.MOV", 2048, 858, false);
    let (progress, cancel) = (AtomicU32::new(0), AtomicBool::new(false));
    let f = proxy::make_in(&cache, &cam, 2048, 858, false, &progress, &cancel).unwrap();
    let info = media::probe(&f).unwrap();
    let v = info.video.unwrap();
    assert_eq!((v.width, v.height), proxy::dims(2048, 858));
    assert_eq!(info.audio_streams, 0);
    // Asked again, the finished copy is handed back at once.
    assert_eq!(
        proxy::make_in(&cache, &cam, 2048, 858, false, &progress, &cancel).unwrap(),
        f
    );
}

#[test]
fn a_folder_of_clips_is_desqueezed() {
    use phosphor_film::{batch, camera::Camera, desqueeze::Desqueeze};
    if !init() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    camera(dir.path(), "P1000001.MOV", 640, 360, true);
    camera(dir.path(), "P1000002.MOV", 640, 360, false);
    std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
    let files = batch::videos_in(dir.path());
    assert_eq!(files.len(), 2);
    let lens = Desqueeze {
        factor: 1.33,
        ..Default::default()
    };
    let out_dir = dir.path().join(batch::OUT_DIR);
    let cancel = AtomicBool::new(false);
    for f in &files {
        let mut last = 0.0;
        let out = batch::run_one(
            f,
            &lens,
            Camera::Normal,
            export::Preset::Jellyfin { hevc: false },
            &out_dir,
            false,
            &cancel,
            |p| last = p,
        )
        .unwrap();
        let info = media::probe(&out).unwrap();
        let v = info.video.unwrap();
        assert_eq!((v.width, v.height), (850, 360), "{}", out.display());
        assert!((info.duration - 2.0).abs() < 0.15);
        assert_eq!(last, 1.0);
    }
    // The originals are as they were, the results beside them, and a
    // second look at the folder doesn't pick the results up.
    assert_eq!(batch::videos_in(dir.path()).len(), 2);
    assert_eq!(std::fs::read_dir(&out_dir).unwrap().count(), 2);
    // Stopped: nothing half-made is left.
    cancel.store(true, Ordering::Relaxed);
    let r = batch::run_one(
        &files[0],
        &lens,
        Camera::VLog,
        export::Preset::Jellyfin { hevc: false },
        &out_dir,
        false,
        &cancel,
        |_| {},
    );
    assert_eq!(r.unwrap_err(), "stopped");
    assert_eq!(std::fs::read_dir(&out_dir).unwrap().count(), 2);
}
