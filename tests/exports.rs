// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Every Silver Screen Export format, made for real and read back.

use gst::prelude::*;
use phosphor_film::export::{plan_with, Options, Preset, Size, SoundFormat};
use phosphor_film::project::{Canvas, Clip, ClipKind, Project, TrackRef};
use phosphor_film::{codecs, edit, export, gstplugin, media, timeline};
use std::path::{Path, PathBuf};

fn ready() -> bool {
    gst::init().unwrap();
    if ges::init().is_err() || gstplugin::register().is_err() {
        return false;
    }
    let ok = ["x264enc", "avdec_h264", "avenc_aac"]
        .iter()
        .all(|e| codecs::element_exists(e));
    if !ok {
        eprintln!("skipped: no codecs here");
    }
    ok
}

fn source(dir: &Path) -> PathBuf {
    let out = dir.join("src & odd name #1.mkv");
    let p = gst::parse::launch(
        "matroskamux name=m ! filesink name=f videotestsrc num-buffers=48 pattern=ball ! \
         video/x-raw,width=320,height=180,framerate=24/1 ! x264enc speed-preset=ultrafast ! h264parse ! m. \
         audiotestsrc num-buffers=96 samplesperbuffer=1000 ! audio/x-raw,rate=48000,channels=2 ! audioconvert ! flacenc ! m.",
    )
    .unwrap()
    .downcast::<gst::Pipeline>()
    .unwrap();
    p.by_name("f")
        .unwrap()
        .set_property("location", out.to_str().unwrap());
    p.set_state(gst::State::Playing).unwrap();
    let m = p
        .bus()
        .unwrap()
        .timed_pop_filtered(
            gst::ClockTime::from_seconds(60),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        )
        .unwrap();
    assert_eq!(m.type_(), gst::MessageType::Eos);
    p.set_state(gst::State::Null).unwrap();
    out
}

fn film(dir: &Path) -> Project {
    let mut p = Project::default();
    p.canvas = Canvas {
        width: 320,
        height: 180,
        fps_num: 24,
        fps_den: 1,
    };
    let kind = ClipKind::Media {
        path: source(dir).display().to_string(),
        has_video: true,
        has_audio: true,
        src_w: 320,
        src_h: 180,
        src_duration: 2.0,
    };
    edit::add_clip(&mut p, TrackRef::Video, Clip::new(kind, 0.0, 2.0), 0.0);
    p
}

fn make(p: &Project, o: &Options, dir: &Path, name: &str) -> media::MediaInfo {
    let plan = plan_with(o, p, &codecs::available_factories()).unwrap();
    let out = dir.join(name).with_extension(plan.extension);
    timeline::render_blocking(p, &plan, &out, false, |_| {})
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(out.exists(), "{name}");
    let i = media::probe(&out).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!((i.duration - 2.0).abs() < 0.2, "{name}: {}", i.duration);
    i
}

#[test]
fn pictures_with_sound() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = film(d.path());
    for (preset, name) in [(Preset::Web, "web"), (Preset::Avi, "old")] {
        let o = Options {
            size: Some(Size::P480),
            fps: Some((30, 1)),
            ..Options::new(preset)
        };
        let i = make(&p, &o, d.path(), name);
        let v = i.video.unwrap();
        assert_eq!((v.width, v.height), (854, 480), "{name}");
        assert!((v.fps - 30.0).abs() < 0.01, "{name} {}", v.fps);
        assert_eq!(i.audio_streams, 1, "{name}");
    }
}

#[test]
fn gif_and_every_sound_format() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = film(d.path());
    let plan = plan_with(
        &Options::new(Preset::Gif),
        &p,
        &codecs::available_factories(),
    )
    .unwrap();
    let out = d.path().join("loop.gif");
    timeline::render_blocking(&p, &plan, &out, false, |_| {}).unwrap();
    let mut o = gif::DecodeOptions::new();
    o.set_color_output(gif::ColorOutput::RGBA);
    let mut r = o.read_info(std::fs::File::open(&out).unwrap()).unwrap();
    assert_eq!((r.width(), r.height()), (320, 180));
    let mut n = 0;
    let mut cs = 0;
    while let Some(f) = r.read_next_frame().unwrap() {
        n += 1;
        cs += f.delay as u32;
    }
    assert!((25..=26).contains(&n), "{n} frames");
    assert!((200..=208).contains(&cs), "{cs}");
    let have = codecs::available_factories();
    for format in [
        SoundFormat::Wav,
        SoundFormat::Flac,
        SoundFormat::Mp3,
        SoundFormat::M4a,
        SoundFormat::Opus,
    ] {
        let o = Options::new(Preset::Sound { format });
        if plan_with(&o, &p, &have).is_err() {
            eprintln!("skipped {format:?}: no encoder");
            continue;
        }
        let i = make(&p, &o, d.path(), &format!("{format:?}"));
        assert!(i.video.is_none(), "{format:?}");
        assert_eq!(i.audio_channels, 2, "{format:?}");
    }
}

#[test]
fn a_missing_clip_stops_the_export_and_leaves_nothing() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let mut p = film(d.path());
    let gone = ClipKind::Media {
        path: d.path().join("gone.mov").display().to_string(),
        has_video: true,
        has_audio: true,
        src_w: 320,
        src_h: 180,
        src_duration: 2.0,
    };
    edit::add_clip(&mut p, TrackRef::Video, Clip::new(gone, 0.0, 2.0), 2.0);
    let plan = plan_with(
        &Options::new(Preset::Web),
        &p,
        &codecs::available_factories(),
    )
    .unwrap();
    let out = d.path().join("film.mp4");
    let e = timeline::render_blocking(&p, &plan, &out, false, |_| {}).unwrap_err();
    assert!(e.contains("gone.mov"), "{e}");
    let left: Vec<_> = std::fs::read_dir(d.path())
        .unwrap()
        .flatten()
        .map(|f| f.file_name())
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
}

/// Every graphics card encoder this computer offers is tried for real, and
/// one that fails is left out instead of breaking exports. Here x264 plays
/// the part, including the looser labels graphics cards need.
#[test]
fn encoders_are_tried_before_they_are_trusted() {
    if !ready() {
        return;
    }
    let mut all = codecs::available_factories();
    assert_eq!(
        phosphor_film::timeline::try_encoder("x264enc", &all),
        Ok(())
    );
    // Not x264, so it goes through the looser labels.
    if codecs::element_exists("openh264enc") {
        assert_eq!(timeline::try_encoder("openh264enc", &all), Ok(()));
    }
    for (n, r) in codecs::gpu_encoders() {
        println!("{n}: {r:?}");
        assert_eq!(all.iter().any(|a| a == n), r.is_ok(), "{n}");
    }
    // Something that says it's an encoder and isn't.
    all.push("nvh264enc-missing".into());
    assert!(phosphor_film::timeline::try_encoder("nvh264enc-missing", &all).is_err());
}

/// Graphics cards write H.264 "high" with extra flags saying which variant
/// it is, and GStreamer then no longer calls it plain "high". 0.2.0 insisted
/// on that, so every NVIDIA export failed with "not-negotiated".
#[test]
fn the_labels_graphics_cards_use_are_accepted() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let plain = d.path().join("plain.264");
    run(&format!(
        "videotestsrc num-buffers=12 ! video/x-raw,width=640,height=360 ! x264enc bframes=0 ! \
         video/x-h264,profile=high,stream-format=byte-stream ! filesink location={}",
        plain.display()
    ))
    .unwrap();
    let bytes = std::fs::read(&plain).unwrap();
    let sps = bytes.windows(4).position(|w| w == [0, 0, 1, 0x67]).unwrap();
    let all = codecs::available_factories();
    let mut plan = export::plan(Preset::Jellyfin { hevc: false }, 1.0, 640, 360, &all).unwrap();
    for factory in ["nvh264enc", "nvcudah264enc", "vah264enc"] {
        plan.video_factory = factory.into();
        for flags in [0x00, 0x08, 0x0c] {
            let mut b = bytes.clone();
            b[sps + 5] = flags;
            let f = d.path().join("card.264");
            std::fs::write(&f, b).unwrap();
            let r = run(&format!(
                "filesrc location={} ! h264parse ! capsfilter caps=\"{}\" ! fakesink",
                f.display(),
                timeline::asked_caps(&plan)
            ));
            assert_eq!(r, Ok(()), "{factory} {flags:#x}");
        }
    }
}

fn run(desc: &str) -> Result<(), String> {
    let p = gst::parse::launch(desc).map_err(|e| e.to_string())?;
    let started = p.set_state(gst::State::Playing);
    let m = p.bus().unwrap().timed_pop_filtered(
        gst::ClockTime::from_seconds(20),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    let _ = p.set_state(gst::State::Null);
    match m.as_ref().map(|m| m.view()) {
        Some(gst::MessageView::Eos(_)) => started.map(|_| ()).map_err(|e| e.to_string()),
        Some(gst::MessageView::Error(e)) => Err(e.debug().unwrap_or_default().to_string()),
        _ => Err("no answer".into()),
    }
}
