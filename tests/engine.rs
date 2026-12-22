// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! End-to-end: make camera-like files, edit them, export, check the result.
//! Needs GStreamer with x264enc (or NVENC), an AAC or Opus encoder, and GES.

use phosphor_film::{audiosync, edit, export, media, project, timeline, titles};
use std::path::{Path, PathBuf};

/// The tests make H.264 camera files, which needs an H.264 encoder.
/// Distros without patented codecs installed skip them (and say so).
fn can_run() -> bool {
    init();
    let ok = ["x264enc", "openh264enc", "nvh264enc"]
        .iter()
        .any(|e| gst::ElementFactory::find(e).is_some())
        && ["avdec_h264", "openh264dec", "nvh264dec"]
            .iter()
            .any(|e| gst::ElementFactory::find(e).is_some());
    if !ok {
        println!("SKIPPED: no H.264 encoder/decoder installed (see docs/CODECS.md)");
    }
    ok
}

fn init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        phosphor_film::gstplugin::add_local_plugin_paths();
        gst::init().unwrap();
        ges::init().unwrap();
        phosphor_film::gstplugin::register().unwrap();
    });
}

fn launch(desc: &str) {
    use gst::prelude::*;
    let p = gst::parse::launch(desc).unwrap();
    p.set_state(gst::State::Playing).unwrap();
    let bus = p.bus().unwrap();
    for msg in bus.iter_timed(gst::ClockTime::from_seconds(120)) {
        match msg.view() {
            gst::MessageView::Eos(_) => break,
            gst::MessageView::Error(e) => panic!("{desc}: {}", e.error()),
            _ => {}
        }
    }
    p.set_state(gst::State::Null).unwrap();
}

/// Write a WAV: quiet room tone with a sharp "clap" burst at `clap_s`.
fn write_wav(path: &Path, secs: f64, clap_s: f64, channels: u16) {
    let rate = 48000u32;
    let n = (secs * rate as f64) as usize;
    let mut seed = 12345u32 ^ (clap_s * 1000.0) as u32;
    let mut data = Vec::with_capacity(n * channels as usize * 2);
    let clap = (clap_s * rate as f64) as usize;
    for i in 0..n {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 2.0;
        let mut v = noise * 0.003;
        if i >= clap && i < clap + 2400 {
            v += noise * 0.9 * (-((i - clap) as f32) / 300.0).exp();
        }
        let s = (v.clamp(-1.0, 1.0) * 32767.0) as i16;
        for _ in 0..channels {
            data.extend_from_slice(&s.to_le_bytes());
        }
    }
    let mut f = Vec::new();
    let byte_rate = rate * channels as u32 * 2;
    f.extend_from_slice(b"RIFF");
    f.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    f.extend_from_slice(b"WAVEfmt ");
    f.extend_from_slice(&16u32.to_le_bytes());
    f.extend_from_slice(&1u16.to_le_bytes());
    f.extend_from_slice(&channels.to_le_bytes());
    f.extend_from_slice(&rate.to_le_bytes());
    f.extend_from_slice(&byte_rate.to_le_bytes());
    f.extend_from_slice(&(channels * 2).to_le_bytes());
    f.extend_from_slice(&16u16.to_le_bytes());
    f.extend_from_slice(b"data");
    f.extend_from_slice(&(data.len() as u32).to_le_bytes());
    f.extend_from_slice(&data);
    std::fs::write(path, f).unwrap();
}

/// A MOV like the camera's: H.264 video + LPCM (S24) sound, clap at `clap_s`.
fn camera_clip(dir: &Path, name: &str, secs: u32, w: u32, h: u32, clap_s: f64) -> PathBuf {
    let out = dir.join(name);
    let wav = dir.join(format!("{name}.wav"));
    write_wav(&wav, secs as f64, clap_s, 2);
    launch(&format!(
        "qtmux name=m ! filesink location={o} \
         videotestsrc num-buffers={frames} pattern=smpte ! video/x-raw,width={w},height={h},framerate=24/1 ! \
         {enc} ! h264parse ! m. \
         filesrc location={wav} ! wavparse ! audioconvert ! audio/x-raw,format=S24LE ! m.",
        o = out.display(),
        frames = secs * 24,
        wav = wav.display(),
        enc = h264_encoder(),
    ));
    out
}

fn h264_encoder() -> &'static str {
    if gst::ElementFactory::find("x264enc").is_some() {
        "x264enc speed-preset=ultrafast key-int-max=24"
    } else if gst::ElementFactory::find("openh264enc").is_some() {
        "videoconvert ! openh264enc"
    } else {
        "nvh264enc"
    }
}

fn wav_recorder(dir: &Path, secs: u32, clap_s: f64) -> PathBuf {
    let out = dir.join("zoom.wav");
    write_wav(&out, secs as f64, clap_s, 1);
    out
}

fn png(dir: &Path) -> PathBuf {
    let out = dir.join("still.png");
    launch(&format!(
        "videotestsrc num-buffers=1 pattern=ball ! video/x-raw,width=1200,height=800 ! pngenc ! filesink location={}",
        out.display()
    ));
    out
}

fn media_clip(path: &Path, start: f64) -> project::Clip {
    let info = media::probe(path).unwrap();
    let v = info.video.clone().unwrap_or_default();
    project::Clip {
        id: 0,
        kind: if info.is_image {
            project::ClipKind::Image {
                path: path.display().to_string(),
                src_w: v.width,
                src_h: v.height,
            }
        } else {
            project::ClipKind::Media {
                path: path.display().to_string(),
                has_video: info.video.is_some(),
                has_audio: info.audio_streams > 0,
                src_w: v.width,
                src_h: v.height,
                src_duration: info.duration,
            }
        },
        start,
        inpoint: 0.0,
        duration: if info.is_image { 3.0 } else { info.duration },
        grade: Default::default(),
        desqueeze: Default::default(),
        volume: 1.0,
        muted: false,
        fx: Default::default(),
    }
}

fn factories() -> Vec<String> {
    phosphor_film::codecs::available_factories()
}

#[test]
fn probe_sync_edit_and_export() {
    if !can_run() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let cam = camera_clip(dir.path(), "P1000001.MOV", 6, 640, 360, 1.5);
    let rec = wav_recorder(dir.path(), 8, 3.25);
    let still = png(dir.path());

    // Probe.
    let info = media::probe(&cam).unwrap();
    let v = info.video.as_ref().unwrap();
    assert_eq!((v.width, v.height), (640, 360));
    assert!((info.duration - 6.0).abs() < 0.1, "{}", info.duration);
    assert!(v.format.starts_with("H.264"), "{}", v.format);

    // Audio sync: camera clap at 1.5 s, recorder clap at 3.25 s => -1.75 s.
    let a = audiosync::decode_mono(&media::to_uri(&cam), 60.0).unwrap();
    let b = audiosync::decode_mono(&media::to_uri(&rec), 60.0).unwrap();
    let r = audiosync::find_offset(&a, &b, audiosync::ANALYSIS_RATE, 30.0).unwrap();
    assert!((r.offset_s + 1.75).abs() < 0.01, "{r:?}");

    // Build a project: camera clip, synced recorder, a picture, a title.
    let mut p = project::Project::default();
    p.canvas = project::Canvas {
        width: 640,
        height: 360,
        fps_num: 24,
        fps_den: 1,
    };
    let cam_id = edit::add_clip(&mut p, project::TrackRef::Video, media_clip(&cam, 0.0), 0.0);
    let rec_id = edit::add_clip(
        &mut p,
        project::TrackRef::Audio(0),
        media_clip(&rec, 0.0),
        0.0,
    );
    edit::move_clip(&mut p, rec_id, r.offset_s).unwrap();
    let img = edit::add_clip(
        &mut p,
        project::TrackRef::Video,
        media_clip(&still, 0.0),
        6.0,
    );
    edit::set_duration(&mut p, img, 2.0).unwrap();
    let mut t = media_clip(&still, 0.0);
    t.kind = project::ClipKind::Title(titles::TitleSpec {
        text: "Phosphor Film\ntest".into(),
        ..Default::default()
    });
    t.duration = 2.0;
    edit::add_clip(&mut p, project::TrackRef::Video, t, 8.0);
    let mut credits = media_clip(&still, 0.0);
    credits.kind = project::ClipKind::Title(titles::TitleSpec::credits(
        "Directed by\nDennis\n\nMade with\nPhosphor Film",
    ));
    credits.duration = 2.0;
    edit::add_clip(&mut p, project::TrackRef::Video, credits, 10.0);
    // A grade with a LUT on the camera clip.
    let lut = dir.path().join("warm.cube");
    let mut cube = String::from("LUT_3D_SIZE 2\n");
    for b in 0..2 {
        for g in 0..2 {
            for rr in 0..2 {
                cube.push_str(&format!(
                    "{} {} {}\n",
                    (rr as f32 * 0.9 + 0.1),
                    g as f32,
                    b as f32 * 0.8
                ));
            }
        }
    }
    std::fs::write(&lut, cube).unwrap();
    {
        let (_, c) = p.find_mut(cam_id).unwrap();
        c.grade.lut = Some(lut.display().to_string());
        c.grade.brightness = 0.3;
    }
    // Cut a second out of the middle on every track.
    edit::delete_range(&mut p, 2.0, 3.0, edit::Scope::All);
    let total = p.duration();
    assert!((total - 11.0).abs() < 0.05, "{total}");

    // Save/load round trip.
    let pf = dir.path().join("t.pfilm");
    p.save(&pf).unwrap();
    let p2 = project::Project::load(&pf).unwrap();
    assert_eq!(p, p2);

    // Export, Jellyfin preset (H.264 so it runs on any test machine).
    let plan = export::plan(
        export::Preset::Jellyfin { hevc: false },
        total,
        640,
        360,
        &factories(),
    )
    .unwrap();
    let out = dir.path().join(format!("out.{}", plan.extension));
    let mut last = 0.0;
    timeline::render_blocking(&p2, &plan, &out, false, |f| last = f).unwrap();
    assert!(last >= 0.99);
    let o = media::probe(&out).unwrap();
    assert!(
        (o.duration - total).abs() < 0.25,
        "exported {} vs {total}",
        o.duration
    );
    let ov = o.video.unwrap();
    assert_eq!((ov.width, ov.height), (640, 360));
    assert!(o.audio_streams >= 1);
}

#[test]
fn anamorphic_export_has_desqueezed_shape() {
    if !can_run() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // 1.33x lens on 16:9 footage -> ~2.37:1.
    let cam = camera_clip(dir.path(), "ana.MOV", 2, 640, 360, 0.5);
    let mut p = project::Project::default();
    let mut c = media_clip(&cam, 0.0);
    c.desqueeze.factor = 1.33;
    let g = c.desqueeze.geometry(640, 360);
    p.canvas = project::Canvas {
        width: g.out_w,
        height: g.out_h,
        fps_num: 24,
        fps_den: 1,
    };
    edit::add_clip(&mut p, project::TrackRef::Video, c, 0.0);
    let plan = export::plan(
        export::Preset::Jellyfin { hevc: false },
        p.duration(),
        g.out_w,
        g.out_h,
        &factories(),
    )
    .unwrap();
    let out = dir.path().join("ana.mkv");
    timeline::render_blocking(&p, &plan, &out, false, |_| {}).unwrap();
    let v = media::probe(&out).unwrap().video.unwrap();
    assert_eq!((v.width, v.height), (850, 360));
}

#[test]
fn animated_titles_attach_and_render() {
    if !can_run() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut p = project::Project::default();
    p.canvas = project::Canvas {
        width: 640,
        height: 360,
        fps_num: 24,
        fps_den: 1,
    };
    for (i, a) in [
        titles::Animation::Rise,
        titles::Animation::Drift,
        titles::Animation::Drop,
    ]
    .into_iter()
    .enumerate()
    {
        let spec = titles::TitleSpec {
            text: format!("Title {i}"),
            animation: a,
            ..Default::default()
        };
        let c = project::Clip {
            id: 0,
            kind: project::ClipKind::Title(spec),
            start: 0.0,
            inpoint: 0.0,
            duration: 1.5,
            grade: Default::default(),
            desqueeze: Default::default(),
            volume: 1.0,
            muted: false,
            fx: Default::default(),
        };
        let at = p.duration();
        edit::add_clip(&mut p, project::TrackRef::Video, c, at);
    }
    let mut eng = timeline::Engine::new(false).unwrap();
    eng.set_output(640, 360, 24, 1);
    eng.rebuild(&p).unwrap();
    drop(eng);
    let plan = export::plan(
        export::Preset::Jellyfin { hevc: false },
        p.duration(),
        640,
        360,
        &factories(),
    )
    .unwrap();
    let out = dir.path().join("titles.mkv");
    timeline::render_blocking(&p, &plan, &out, false, |_| {}).unwrap();
    assert!((media::probe(&out).unwrap().duration - 4.5).abs() < 0.2);
}

/// First frame of a file as RGB, decoded with GStreamer.
fn first_frame_rgb(path: &Path) -> (u32, u32, Vec<u8>) {
    use gst::prelude::*;
    let p = gst::parse::launch(&format!(
        "filesrc location=\"{}\" ! decodebin ! videoconvert ! video/x-raw,format=RGB ! appsink name=s sync=false",
        path.display()
    ))
    .unwrap()
    .downcast::<gst::Pipeline>()
    .unwrap();
    let sink = p
        .by_name("s")
        .unwrap()
        .downcast::<gst_app::AppSink>()
        .unwrap();
    p.set_state(gst::State::Playing).unwrap();
    let sample = sink
        .try_pull_sample(gst::ClockTime::from_seconds(20))
        .expect("a frame");
    p.set_state(gst::State::Null).unwrap();
    let caps = sample.caps().unwrap();
    let s = caps.structure(0).unwrap();
    let (w, h) = (
        s.get::<i32>("width").unwrap() as u32,
        s.get::<i32>("height").unwrap() as u32,
    );
    let buf = sample.buffer().unwrap().map_readable().unwrap();
    let stride = (buf.len() / h as usize) as u32;
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        let row = &buf[(y * stride) as usize..(y * stride + w * 3) as usize];
        out.extend_from_slice(row);
    }
    (w, h, out)
}

/// Width in pixels of the first SMPTE colour bar on row `y`.
fn first_bar_width(w: u32, rgb: &[u8], y: u32) -> u32 {
    let px = |x: u32| {
        let o = ((y * w + x) * 3) as usize;
        (rgb[o] as i32, rgb[o + 1] as i32, rgb[o + 2] as i32)
    };
    let c0 = px(2);
    (2..w)
        .find(|&x| {
            let c = px(x);
            (c.0 - c0.0).abs() + (c.1 - c0.1).abs() + (c.2 - c0.2).abs() > 120
        })
        .unwrap_or(w)
}

#[test]
fn keep_recorded_pixels_export_is_not_resampled() {
    if !can_run() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let cam = camera_clip(dir.path(), "squeezed.MOV", 2, 640, 360, 0.5);
    let (sw, _, src) = first_frame_rgb(&cam);
    let src_bar = first_bar_width(sw, &src, 60);

    let mut p = project::Project::default();
    let mut c = media_clip(&cam, 0.0);
    c.desqueeze.factor = 1.33;
    edit::add_clip(&mut p, project::TrackRef::Video, c, 0.0);
    phosphor_film::anamorphic::follow_canvas(&mut p);
    assert_eq!((p.canvas.width, p.canvas.height), (850, 360));
    p.canvas.fps_num = 24;
    p.canvas.fps_den = 1;
    let f = phosphor_film::anamorphic::uniform_squeeze(&p).unwrap();
    let plan = export::plan(
        export::Preset::Jellyfin { hevc: false },
        p.duration(),
        850,
        360,
        &factories(),
    )
    .unwrap();
    let plan = export::keep_recorded_pixels(plan, 850, 360, f).unwrap();
    let out = std::env::temp_dir().join("pf-kept.mkv");
    timeline::render_blocking(&p, &plan, &out, false, |_| {}).unwrap();

    let info = media::probe(&out).unwrap();
    let v = info.video.unwrap();
    assert_eq!((v.width, v.height), (640, 360));
    assert!(
        (info.pixel_aspect - 1.33).abs() < 0.01,
        "pixel aspect {}",
        info.pixel_aspect
    );
    let (ow, _, rgb) = first_frame_rgb(&out);
    let out_bar = first_bar_width(ow, &rgb, 60);
    assert!(
        (out_bar as i32 - src_bar as i32).abs() <= 2,
        "bar {out_bar} vs source {src_bar}: picture was resampled"
    );
}
