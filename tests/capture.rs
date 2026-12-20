// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Capture recorder with test sources standing in for a capture card.

use gst::prelude::*;
use phosphor_film::{capture, desqueeze::Desqueeze, media};

fn init() -> bool {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        phosphor_film::gstplugin::add_local_plugin_paths();
        gst::init().unwrap();
        ges::init().unwrap();
        phosphor_film::gstplugin::register().unwrap();
    });
    let av = phosphor_film::codecs::available_factories();
    let ok = capture::pick_encoder(&av, 1920).is_some()
        && ["avdec_h264", "openh264dec", "avdec_h265"]
            .iter()
            .any(|e| gst::ElementFactory::find(e).is_some());
    if !ok {
        println!("SKIPPED: no H.264/HEVC encoder+decoder installed");
    }
    ok
}

fn mode(w: u32, h: u32, mjpeg: bool) -> capture::Mode {
    capture::Mode {
        width: w,
        height: h,
        fps_num: 30,
        fps_den: 1,
        format: if mjpeg { "MJPEG".into() } else { "I420".into() },
        caps: if mjpeg {
            format!("image/jpeg,width={w},height={h},framerate=30/1")
        } else {
            format!("video/x-raw,format=I420,width={w},height={h},framerate=30/1")
        },
    }
}

/// A live test source shaped like a capture card in that mode.
fn fake_card(m: &capture::Mode) -> gst::Element {
    let desc = if m.mjpeg() {
        format!("videotestsrc is-live=true pattern=smpte ! video/x-raw,width={},height={},framerate=30/1 ! jpegenc", m.width, m.height)
    } else {
        format!("videotestsrc is-live=true pattern=smpte ! video/x-raw,format=I420,width={},height={},framerate=30/1 ! identity", m.width, m.height)
    };
    gst::parse::bin_from_description(&desc, true)
        .unwrap()
        .upcast()
}

fn fake_mic() -> gst::Element {
    gst::parse::bin_from_description(
        "audiotestsrc is-live=true wave=sine volume=0.3 ! audio/x-raw,rate=48000,channels=2 ! identity",
        true,
    )
    .unwrap()
    .upcast()
}

fn record(settings: &capture::Settings, secs: f64) -> std::path::PathBuf {
    let sink = gst::ElementFactory::make("fakesink").build().unwrap();
    let r = capture::start(
        settings,
        fake_card(&settings.mode),
        Some(fake_mic()),
        sink,
        true,
    )
    .unwrap();
    let t = std::time::Instant::now();
    let mut saw_level = false;
    while t.elapsed().as_secs_f64() < secs {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let (peak, err) = r.poll();
        assert!(err.is_none(), "{err:?}");
        saw_level |= peak.is_some();
    }
    assert!(saw_level, "no audio level messages");
    let (path, len) = r.stop().unwrap().unwrap();
    assert!(len >= secs - 0.1);
    path
}

#[test]
fn keeps_original_and_tags_the_lens() {
    if !init() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = Desqueeze {
        factor: 1.33,
        lens_name: Some("Test 1.33".into()),
        ..Default::default()
    };
    let s = capture::Settings {
        mode: mode(640, 360, false),
        desqueeze: d.clone(),
        bake: false,
        out_dir: dir.path().into(),
    };
    let p = record(&s, 2.0);
    let _ = std::fs::copy(&p, std::env::temp_dir().join("pf-capture.mkv"));
    let info = media::probe(&p).unwrap();
    let v = info.video.unwrap();
    assert_eq!((v.width, v.height), (640, 360));
    assert!(info.audio_streams >= 1);
    assert!((info.duration - 2.0).abs() < 0.5, "{}", info.duration);
    assert_eq!(info.lens_tag, Some(d), "lens tag missing from the capture");
}

#[test]
fn bakes_desqueeze_from_mjpeg_card() {
    if !init() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = Desqueeze {
        factor: 1.5,
        ..Default::default()
    };
    let s = capture::Settings {
        mode: mode(640, 360, true),
        desqueeze: d,
        bake: true,
        out_dir: dir.path().into(),
    };
    let p = record(&s, 2.0);
    let info = media::probe(&p).unwrap();
    let v = info.video.unwrap();
    assert_eq!((v.width, v.height), (960, 360));
    assert_eq!(
        info.lens_tag, None,
        "baked files must not be desqueezed twice"
    );
}

#[test]
fn preview_only_writes_nothing() {
    if !init() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let s = capture::Settings {
        mode: mode(320, 240, false),
        desqueeze: Desqueeze {
            factor: 2.0,
            ..Default::default()
        },
        bake: false,
        out_dir: dir.path().join("x"),
    };
    let sink = gst::ElementFactory::make("fakesink").build().unwrap();
    let r = capture::start(&s, fake_card(&s.mode), None, sink, false).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(r.poll().1.is_none());
    assert!(r.stop().unwrap().is_none());
    assert!(!dir.path().join("x").exists());
    assert!((s.preview_aspect() - 2.0 * 320.0 / 240.0).abs() < 0.01);
}
