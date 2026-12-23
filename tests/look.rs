// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Does the finished film look (and sound) right? Every test exports a real
//! file and reads the colours and loudness back.

use gst::prelude::*;
use phosphor_film::{
    audiosync, captions, codecs, edit, export,
    fx::{ClipFx, Motion, TransitionKind},
    grade::{ChromaKey, Style},
    media,
    project::{Canvas, Clip, ClipKind, Project, TrackRef},
    timeline,
    titles::{Animation, TitleSpec},
};
use std::path::{Path, PathBuf};

fn ready() -> bool {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        phosphor_film::gstplugin::add_local_plugin_paths();
        gst::init().unwrap();
        ges::init().unwrap();
        phosphor_film::gstplugin::register().unwrap();
    });
    let ok = codecs::element_exists("x264enc") && codecs::element_exists("avdec_h264");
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
        .iter_timed(gst::ClockTime::from_seconds(120))
    {
        match msg.view() {
            gst::MessageView::Eos(_) => break,
            gst::MessageView::Error(e) => panic!("{desc}: {}", e.error()),
            _ => {}
        }
    }
    p.set_state(gst::State::Null).unwrap();
}

/// A single-colour clip with a steady tone.
fn solid(dir: &Path, name: &str, rgb: u32, secs: u32) -> PathBuf {
    let out = dir.join(name);
    launch(&format!(
        "matroskamux name=m ! filesink location={} videotestsrc num-buffers={} pattern=solid-color foreground-color={} ! \
         video/x-raw,width=320,height=180,framerate=24/1 ! x264enc speed-preset=ultrafast ! h264parse ! m. \
         audiotestsrc num-buffers={} samplesperbuffer=1000 volume=0.5 freq=440 ! audio/x-raw,rate=48000,channels=2 ! audioconvert ! flacenc ! m.",
        out.display(),
        secs * 24,
        0xFF00_0000u32 | rgb,
        secs * 48,
    ));
    out
}

fn clip(path: &Path) -> Clip {
    let info = media::probe(path).unwrap();
    let v = info.video.clone().unwrap_or_default();
    let kind = if info.is_image {
        ClipKind::Image {
            path: path.display().to_string(),
            src_w: v.width,
            src_h: v.height,
        }
    } else {
        ClipKind::Media {
            path: path.display().to_string(),
            has_video: info.video.is_some(),
            has_audio: info.audio_streams > 0,
            src_w: v.width,
            src_h: v.height,
            src_duration: info.duration,
        }
    };
    Clip::new(kind, 0.0, if info.is_image { 3.0 } else { info.duration })
}

fn film(w: u32, h: u32) -> Project {
    let mut p = Project::default();
    p.canvas = Canvas {
        width: w,
        height: h,
        fps_num: 24,
        fps_den: 1,
    };
    p.canvas_auto = false;
    p
}

fn put(p: &mut Project, t: TrackRef, c: Clip, at: f64) -> u64 {
    edit::add_clip(p, t, c, at)
}

fn export(p: &Project, dir: &Path) -> PathBuf {
    export_at(p, dir, None)
}

fn export_at(p: &Project, dir: &Path, fps: Option<(i32, i32)>) -> PathBuf {
    let mut plan = export::plan(
        export::Preset::Jellyfin { hevc: false },
        p.duration(),
        p.canvas.width,
        p.canvas.height,
        &codecs::available_factories(),
    )
    .unwrap();
    plan.fps = fps;
    let out = dir.join("film.mkv");
    timeline::render_blocking(p, &plan, &out, false, |_| {}).unwrap();
    assert!(
        (media::probe(&out).unwrap().duration - p.duration()).abs() < 0.2,
        "length"
    );
    out
}

/// When each picture of a file is shown.
fn frame_times(out: &Path) -> Vec<f64> {
    let p = gst::parse::launch(&format!(
        "filesrc location={} ! decodebin ! video/x-raw ! appsink name=s sync=false",
        out.display()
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
    let mut times = Vec::new();
    while let Ok(s) = sink.pull_sample() {
        times.push(s.buffer().unwrap().pts().unwrap().nseconds() as f64 / 1e9);
    }
    p.set_state(gst::State::Null).unwrap();
    times
}

fn is(c: [u8; 3], want: u32) -> bool {
    let w = [
        (want >> 16 & 255) as i32,
        (want >> 8 & 255) as i32,
        (want & 255) as i32,
    ];
    (0..3).all(|i| (c[i] as i32 - w[i]).abs() <= 22)
}

#[track_caller]
fn expect(out: &Path, t: f64, x: f64, y: f64, want: u32) {
    let f = media::frame_at(out, t, 640).unwrap();
    let c = f.at(x, y);
    assert!(
        is(c, want),
        "at {t} s, ({x}, {y}): {c:?}, wanted {want:06x}"
    );
}

/// Average level of the sound between two times.
fn level(out: &Path, a: f64, b: f64) -> f32 {
    let s = audiosync::decode_mono(&media::to_uri(out), 60.0).unwrap();
    let r = audiosync::ANALYSIS_RATE as f64;
    let s = &s[(a * r) as usize..((b * r) as usize).min(s.len())];
    (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).sqrt()
}

const RED: u32 = 0xC03030;
const BLUE: u32 = 0x3040C0;
const GREEN: u32 = 0x00B140;

#[test]
fn crossfade_mixes_and_slides_move() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let (r, b) = (
        solid(d.path(), "r.mkv", RED, 4),
        solid(d.path(), "b.mkv", BLUE, 4),
    );
    let mut p = film(320, 180);
    put(&mut p, TrackRef::Video, clip(&r), 0.0);
    let b1 = put(&mut p, TrackRef::Video, clip(&b), 4.0);
    let r2 = put(&mut p, TrackRef::Video, clip(&r), 8.0);
    edit::set_transition(&mut p, b1, Some(TransitionKind::Crossfade), 1.0).unwrap();
    edit::set_transition(&mut p, r2, Some(TransitionKind::SlideLeft), 1.0).unwrap();
    // red 0-3, mix 3-4, blue 4-6, slide 6-7, red 7-10
    let out = export(&p, d.path());
    expect(&out, 1.0, 0.5, 0.5, RED);
    expect(&out, 3.5, 0.5, 0.5, 0x783878);
    expect(&out, 5.0, 0.5, 0.5, BLUE);
    expect(&out, 6.5, 0.2, 0.5, BLUE);
    expect(&out, 6.5, 0.8, 0.5, RED);
    expect(&out, 8.0, 0.5, 0.5, RED);
    // Sound carries straight through.
    assert!(level(&out, 1.0, 2.0) > 0.2 && level(&out, 8.0, 9.0) > 0.2);
}

#[test]
fn dip_push_and_fades() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let (r, b) = (
        solid(d.path(), "r.mkv", RED, 4),
        solid(d.path(), "b.mkv", BLUE, 4),
    );
    let mut p = film(320, 180);
    let mut first = clip(&r);
    first.fx.fade_in = 1.0;
    first.fx.sound_fade_in = 2.0;
    put(&mut p, TrackRef::Video, first, 0.0);
    let b1 = put(&mut p, TrackRef::Video, clip(&b), 4.0);
    let mut last = clip(&r);
    last.fx.fade_out = 1.0;
    let r2 = put(&mut p, TrackRef::Video, last, 8.0);
    edit::set_transition(&mut p, b1, Some(TransitionKind::DipBlack), 1.0).unwrap();
    edit::set_transition(&mut p, r2, Some(TransitionKind::Push), 1.0).unwrap();
    let out = export(&p, d.path());
    expect(&out, 0.0, 0.5, 0.5, 0x000000);
    expect(&out, 0.5, 0.5, 0.5, 0x601818);
    expect(&out, 2.0, 0.5, 0.5, RED);
    expect(&out, 3.5, 0.5, 0.5, 0x000000);
    expect(&out, 5.0, 0.5, 0.5, BLUE);
    expect(&out, 6.5, 0.2, 0.5, BLUE);
    expect(&out, 6.5, 0.8, 0.5, RED);
    expect(&out, 9.5, 0.5, 0.5, 0x601818);
    assert!(level(&out, 0.0, 0.3) < 0.06, "{}", level(&out, 0.0, 0.3));
    assert!(level(&out, 2.2, 2.8) > 0.2);
}

#[test]
fn speed_changes_length_picture_and_sound() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    // One file: red for 2 s, then blue for 2 s.
    let (r, b) = (
        solid(d.path(), "r.mkv", RED, 2),
        solid(d.path(), "b.mkv", BLUE, 2),
    );
    let mut p = film(320, 180);
    put(&mut p, TrackRef::Video, clip(&r), 0.0);
    put(&mut p, TrackRef::Video, clip(&b), 2.0);
    let two = export(&p, d.path());
    let both = d.path().join("both.mkv");
    std::fs::rename(two, &both).unwrap();

    for (speed, want) in [(2.0, 2.0), (0.5, 8.0)] {
        let mut p = film(320, 180);
        let id = put(&mut p, TrackRef::Video, clip(&both), 0.0);
        edit::set_speed(&mut p, id, speed).unwrap();
        // Some AAC encoders leave the sound a little longer than the picture.
        assert!((p.duration() - want).abs() < 0.15, "{}", p.duration());
        let out = export(&p, d.path());
        expect(&out, want * 0.25, 0.5, 0.5, RED);
        expect(&out, want * 0.75, 0.5, 0.5, BLUE);
        // Pitch is kept: still a loud tone, all the way through.
        assert!(
            level(&out, want * 0.6, want * 0.9) > 0.15,
            "sound at {speed}x"
        );
    }

    // Slow motion on the middle second only, with a fade that must still
    // land in the right place inside sped-up footage.
    let mut p = film(320, 180);
    put(&mut p, TrackRef::Video, clip(&both), 0.0);
    edit::set_speed_range(&mut p, 1.0, 2.0, 0.25).unwrap();
    p.video.clips.last_mut().unwrap().fx.fade_out = 1.0;
    let out = export(&p, d.path());
    expect(&out, 4.5, 0.5, 0.5, RED);
    expect(&out, 5.5, 0.5, 0.5, BLUE);
    expect(&out, 6.5, 0.5, 0.5, 0x182060);
}

#[test]
fn picture_in_picture_labels_and_opacity() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let (r, b) = (
        solid(d.path(), "r.mkv", RED, 4),
        solid(d.path(), "b.mkv", BLUE, 4),
    );
    let mut p = film(320, 180);
    put(&mut p, TrackRef::Video, clip(&r), 0.0);
    let mut pip = clip(&b);
    pip.fx.zoom = 0.3;
    pip.fx.pos = [0.33, -0.33];
    put(&mut p, TrackRef::Overlay(0), pip, 0.0);
    let mut ghost = clip(&b);
    ghost.fx.opacity = 0.5;
    ghost.fx.zoom = 0.3;
    ghost.fx.pos = [-0.33, -0.33];
    put(&mut p, TrackRef::Overlay(1), ghost, 0.0);
    let out = export(&p, d.path());
    expect(&out, 2.0, 0.83, 0.17, BLUE);
    expect(&out, 2.0, 0.17, 0.17, 0x783878);
    expect(&out, 2.0, 0.5, 0.5, RED);
    expect(&out, 2.0, 0.83, 0.6, RED);

    // A name label: see-through except for its letters.
    let mut p = film(320, 180);
    put(&mut p, TrackRef::Video, clip(&r), 0.0);
    let spec = TitleSpec {
        text: "MMMMMM".into(),
        background: 0,
        color: 0xFFFF_FFFF,
        size: 0.3,
        animation: Animation::None,
        ..Default::default()
    };
    put(
        &mut p,
        TrackRef::Overlay(0),
        Clip::new(ClipKind::Title(spec), 0.0, 2.0),
        1.0,
    );
    let out = export(&p, d.path());
    expect(&out, 2.0, 0.5, 0.05, RED);
    let f = media::frame_at(&out, 2.0, 320).unwrap();
    let white = f
        .rgb
        .chunks(3)
        .filter(|c| c.iter().all(|v| *v > 190))
        .count();
    assert!(white > 400, "letters: {white}");
    expect(&out, 3.5, 0.5, 0.5, RED);
}

#[test]
fn green_screen_shows_the_background() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let b = solid(d.path(), "b.mkv", BLUE, 3);
    // A red "person" in the middle of a green wall.
    let g = d.path().join("g.mkv");
    launch(&format!(
        "compositor name=c sink_1::xpos=110 sink_1::ypos=40 ! video/x-raw,width=320,height=180 ! x264enc speed-preset=ultrafast bitrate=8000 ! h264parse ! matroskamux ! filesink location={} \
         videotestsrc num-buffers=72 pattern=solid-color foreground-color={} ! video/x-raw,width=320,height=180,framerate=24/1 ! c.sink_0 \
         videotestsrc num-buffers=72 pattern=solid-color foreground-color={} ! video/x-raw,width=100,height=140,framerate=24/1 ! c.sink_1",
        g.display(),
        0xFF00_0000u32 | GREEN,
        0xFF00_0000u32 | 0xD09070,
    ));
    let still = media::frame_at(&g, 1.0, 320).unwrap();
    let color = ChromaKey::detect(&still.rgb).expect("finds the green");
    for gpu in [false, true] {
        if gpu && !phosphor_film::gstplugin::gpu_grade_works() {
            println!("GPU half skipped: no OpenGL here");
            continue;
        }
        let mut p = film(320, 180);
        put(&mut p, TrackRef::Video, clip(&b), 0.0);
        let mut k = clip(&g);
        k.grade.key = Some(ChromaKey {
            color,
            ..Default::default()
        });
        put(&mut p, TrackRef::Overlay(0), k, 0.0);
        let plan = export::plan(
            export::Preset::Jellyfin { hevc: false },
            3.0,
            320,
            180,
            &codecs::available_factories(),
        )
        .unwrap();
        let out = d.path().join("k.mkv");
        timeline::render_blocking(&p, &plan, &out, gpu, |_| {}).unwrap();
        expect(&out, 1.5, 0.1, 0.5, BLUE);
        expect(&out, 1.5, 0.95, 0.9, BLUE);
        let c = media::frame_at(&out, 1.5, 320).unwrap().at(0.5, 0.6);
        assert!(c[0] > 170 && c[2] < 150, "person kept (gpu {gpu}): {c:?}");
    }
}

#[test]
fn crop_turn_flip_styles_and_shorts() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    // Left half red, right half blue.
    let s = d.path().join("s.png");
    launch(&format!(
        "compositor name=c sink_1::xpos=160 ! video/x-raw,width=320,height=180 ! pngenc ! filesink location={} \
         videotestsrc num-buffers=1 pattern=solid-color foreground-color={} ! video/x-raw,width=160,height=180 ! c.sink_0 \
         videotestsrc num-buffers=1 pattern=solid-color foreground-color={} ! video/x-raw,width=160,height=180 ! c.sink_1",
        s.display(),
        0xFF00_0000u32 | RED,
        0xFF00_0000u32 | BLUE,
    ));
    let mut p = film(320, 180);
    let mut at = 0.0;
    let mut add = |p: &mut Project, f: &dyn Fn(&mut Clip)| {
        let mut c = clip(&s);
        c.duration = 1.0;
        f(&mut c);
        put(p, TrackRef::Video, c, at);
        at += 1.0;
    };
    add(&mut p, &|c| c.fx.flip_h = true);
    add(&mut p, &|c| c.fx.rotate = 90); // red on top
    add(&mut p, &|c| c.fx.crop = [0.45, 0.0, 0.0, 0.0]); // nearly all blue
    add(&mut p, &|c| c.grade.style = Style::BlackWhite);
    add(&mut p, &|c| c.fx.motion = Motion::SlowZoomIn);
    add(&mut p, &|c| {
        c.fx.spatial.vhs = 100.0;
        c.fx.spatial.blur = 40.0;
        c.fx.spatial.vignette = 50.0;
    });
    let out = export(&p, d.path());
    expect(&out, 0.5, 0.2, 0.5, BLUE);
    expect(&out, 0.5, 0.8, 0.5, RED);
    expect(&out, 1.5, 0.5, 0.2, RED);
    expect(&out, 1.5, 0.5, 0.8, BLUE);
    expect(&out, 2.5, 0.3, 0.5, BLUE);
    let g = media::frame_at(&out, 3.5, 320).unwrap().at(0.2, 0.5);
    assert!((g[0] as i32 - g[2] as i32).abs() < 8, "{g:?}");
    expect(&out, 4.5, 0.2, 0.5, RED);

    // The same picture filling a vertical short, slid to its blue side.
    let mut p = film(180, 320);
    let mut c = clip(&s);
    c.fx = ClipFx {
        fill: Some(true),
        pos: [-0.9, 0.0],
        ..Default::default()
    };
    put(&mut p, TrackRef::Video, c, 0.0);
    let out = export(&p, d.path());
    expect(&out, 1.0, 0.5, 0.05, BLUE);
    expect(&out, 1.0, 0.5, 0.95, BLUE);
}

#[test]
fn captions_are_drawn_at_their_time() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = solid(d.path(), "r.mkv", RED, 4);
    let mut p = film(640, 360);
    put(&mut p, TrackRef::Video, clip(&r), 0.0);
    p.caption_style.size = 0.1;
    p.captions = vec![
        captions::Caption {
            start: 1.0,
            end: 2.0,
            text: "Tom & <Jerry> 100%".into(),
        },
        captions::Caption {
            start: 1.8,
            end: 3.0,
            text: "overlapping".into(),
        },
    ];
    let out = export(&p, d.path());
    let bright = |t: f64| {
        let f = media::frame_at(&out, t, 640).unwrap();
        let from = f.rgb.len() * 3 / 4;
        f.rgb[from / 3 * 3..]
            .chunks(3)
            .filter(|c| c.iter().all(|v| *v > 190))
            .count()
    };
    assert_eq!(bright(0.5), 0);
    assert!(bright(1.5) > 150, "{}", bright(1.5));
    assert!(bright(2.5) > 150, "{}", bright(2.5));
    assert_eq!(bright(3.5), 0);
}

#[test]
fn dubbing_music_and_voice_removal() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = solid(d.path(), "r.mkv", RED, 6);
    let mut p = film(320, 180);
    let id = put(&mut p, TrackRef::Video, clip(&r), 0.0);
    edit::silence_range(&mut p, 2.0, 4.0);
    let out = export(&p, d.path());
    assert!(level(&out, 0.5, 1.5) > 0.2);
    assert!(level(&out, 2.3, 3.7) < 0.01);
    assert!(level(&out, 4.5, 5.5) > 0.2);
    // The tone is identical left and right, like a centred voice.
    let mut p = film(320, 180);
    let id2 = put(&mut p, TrackRef::Video, clip(&r), 0.0);
    p.find_mut(id2).unwrap().1.fx.remove_voice = true;
    let out = export(&p, d.path());
    // A centre cut, not AI separation: it must take away most, not all.
    assert!(level(&out, 1.0, 5.0) < 0.07, "{}", level(&out, 1.0, 5.0));
    let _ = id;
}

/// A phone clip: stored sideways with a "turn me" tag. Upright it is blue
/// on top and red below.
#[test]
fn phone_clips_stand_up_and_crop_the_right_side() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/phone.mp4");
    let i = media::probe(&f).unwrap().video.unwrap();
    assert_eq!((i.width, i.height), (90, 160));
    let mut p = film(180, 320);
    let id = put(&mut p, TrackRef::Video, clip(&f), 0.0);
    let out = export(&p, d.path());
    expect(&out, 1.0, 0.5, 0.25, BLUE);
    expect(&out, 1.0, 0.5, 0.75, RED);
    expect(&out, 1.0, 0.03, 0.75, RED);
    p.find_mut(id).unwrap().1.fx.crop = [0.0, 0.5, 0.0, 0.0];
    let out = export(&p, d.path());
    expect(&out, 1.0, 0.5, 0.25, RED);
    expect(&out, 1.0, 0.5, 0.75, RED);
}

/// What goes behind a green screen: a picture, a video that has to loop, or
/// a blurred copy beside wide footage in a vertical film.
#[test]
fn backgrounds_fill_in_behind() {
    use phosphor_film::fx::{Background, Behind};
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let g = solid(d.path(), "g.mkv", GREEN, 5);
    let b = solid(d.path(), "b.mkv", BLUE, 2);
    let r = solid(d.path(), "r.mkv", RED, 4);
    let png = d.path().join("red.png");
    launch(&format!(
        "videotestsrc num-buffers=1 pattern=solid-color foreground-color={} ! video/x-raw,width=64,height=64 ! videoconvert ! pngenc ! filesink location={}",
        0xFF00_0000u32 | RED,
        png.display()
    ));
    let mut p = film(320, 180);
    let id = put(&mut p, TrackRef::Video, clip(&g), 0.0);
    {
        let c = p.find_mut(id).unwrap().1;
        c.grade.key = Some(Default::default());
        c.fx.background = Some(Background {
            what: Behind::Picture {
                path: png.display().to_string(),
                w: 64,
                h: 64,
            },
            blur: 0.0,
        });
    }
    let out = export(&p, d.path());
    expect(&out, 2.5, 0.05, 0.05, RED);
    // A two-second video behind five seconds: still there at the end.
    p.find_mut(id).unwrap().1.fx.background = Some(Background {
        what: Behind::Video {
            path: b.display().to_string(),
            w: 320,
            h: 180,
            length: 2.0,
        },
        blur: 30.0,
    });
    let out = export(&p, d.path());
    for t in [0.5, 1.95, 2.05, 3.5, 4.8] {
        expect(&out, t, 0.5, 0.5, BLUE);
    }
    // Wide footage in a tall film, all of it, over a blurred copy.
    let mut p = film(180, 320);
    let id = put(&mut p, TrackRef::Video, clip(&r), 0.0);
    p.find_mut(id).unwrap().1.fx.fill = Some(false);
    let bare = export(&p, d.path());
    expect(&bare, 1.0, 0.5, 0.05, 0);
    p.find_mut(id).unwrap().1.fx.background = Some(Background {
        what: Behind::Itself,
        blur: 60.0,
    });
    let out = export(&p, d.path());
    expect(&out, 1.0, 0.5, 0.05, RED);
    expect(&out, 1.0, 0.5, 0.5, RED);
}

/// The assistant's look at the film shows effects, and the last instant too.
#[test]
fn a_frame_of_the_finished_film() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = solid(d.path(), "r.mkv", RED, 2);
    let mut p = film(640, 360);
    let id = put(&mut p, TrackRef::Video, clip(&r), 0.0);
    p.find_mut(id).unwrap().1.grade.style = phosphor_film::grade::Style::BlackWhite;
    for t in [0.0, 1.0, 2.0] {
        let j = timeline::frame_jpeg(&p, t, 320).unwrap();
        assert_eq!(&j[..3], [0xFF, 0xD8, 0xFF]);
        let f = d.path().join("f.jpg");
        std::fs::write(&f, j).unwrap();
        let s = media::frame_at(&f, 0.0, 320).unwrap();
        assert_eq!((s.width, s.height), (320, 180));
        let c = s.at(0.5, 0.5);
        assert!(
            c.iter().max().unwrap() - c.iter().min().unwrap() < 12,
            "{c:?}"
        );
        assert!(c[0] > 40, "{c:?}");
    }
}

/// Cuts land on their exact frame, and a player may jump to any moment.
/// Twenty-three-frame photos of alternating shape make the encoder want
/// key frames closer together than x264 and x265 like by default.
#[test]
fn cuts_are_frame_exact_and_every_jump_is_clean() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let (r, b) = (
        solid(d.path(), "r.mkv", RED, 4),
        solid(d.path(), "b.mkv", BLUE, 4),
    );
    let still = |src: &Path, name: &str| {
        let s = d.path().join(name);
        launch(&format!(
            "filesrc location={} ! decodebin ! videoconvert ! pngenc snapshot=true ! filesink location={}",
            src.display(),
            s.display()
        ));
        s
    };
    let (rs, bs) = (still(&r, "r.png"), still(&b, "b.png"));
    let mut p = film(320, 180);
    let len = 23.0 / 24.0;
    for i in 0..5 {
        let mut c = clip(if i % 2 == 0 { &rs } else { &bs });
        c.duration = len;
        // A turned photo reaches the mixer in another shape.
        c.fx.rotate = if i % 2 == 0 { 0 } else { 180 };
        put(&mut p, TrackRef::Video, c, i as f64 * len);
    }
    let out = export(&p, d.path());
    for i in 0..5 * 23 {
        let want = if (i / 23) % 2 == 0 { RED } else { BLUE };
        // The edges, and a scatter in between.
        if i % 23 < 2 || i % 23 > 20 || i % 7 == 0 {
            expect(&out, (i as f64 + 0.5) / 24.0, 0.5, 0.5, want);
        }
    }
}

/// A 24 fps film saved at 30 fps, with a caption between frames: the right
/// number of evenly spaced pictures, cuts in place, nothing black.
#[test]
fn another_frame_rate_stays_even() {
    if !ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let (r, b) = (
        solid(d.path(), "r.mkv", RED, 2),
        solid(d.path(), "b.mkv", BLUE, 2),
    );
    let mut p = film(320, 180);
    let len = 23.0 / 24.0;
    for i in 0..4 {
        let mut c = clip(if i % 2 == 0 { &r } else { &b });
        c.duration = len;
        put(&mut p, TrackRef::Video, c, i as f64 * len);
    }
    p.captions.push(phosphor_film::captions::Caption {
        start: 1.013,
        end: 2.377,
        text: "Between frames".into(),
    });
    let out = export_at(&p, d.path(), Some((30, 1)));
    let times = frame_times(&out);
    assert!((times.len() as i64 - 115).abs() <= 1, "{}", times.len());
    for w in times.windows(2) {
        assert!((w[1] - w[0] - 1.0 / 30.0).abs() < 0.002, "{w:?}");
    }
    for i in 0..times.len() {
        let t = times[i] + 0.016;
        let scene = t / len;
        if (scene - scene.round()).abs() > 0.04 {
            let want = if scene as u32 % 2 == 0 { RED } else { BLUE };
            expect(&out, t, 0.5, 0.3, want);
        }
    }
}

/// Letters take the share of the picture they were given, in a small film
/// and a big one: GStreamer rescales text by the width unless told not to.
#[test]
fn text_is_the_size_it_says() {
    if !ready() {
        return;
    }
    for (w, h) in [(320, 180), (1280, 720)] {
        let d = tempfile::tempdir().unwrap();
        let mut p = film(w, h);
        let mut spec = phosphor_film::titles::TitleSpec::default();
        spec.text = "HHH".into();
        spec.size = 0.2;
        spec.background = 0xFF00_0000;
        spec.animation = phosphor_film::titles::Animation::None;
        let mut c = clip(&solid(d.path(), "x.mkv", RED, 1));
        c.kind = ClipKind::Title(spec);
        c.duration = 1.0;
        put(&mut p, TrackRef::Video, c, 0.0);
        let s = phosphor_film::media::frame_at(&export(&p, d.path()), 0.5, w).unwrap();
        let white = (0..200)
            .filter(|i| {
                let y = *i as f64 / 200.0;
                (0..300).any(|x| s.at(x as f64 / 300.0, y).iter().all(|v| *v > 200))
            })
            .count() as f64
            / 200.0;
        // Capitals are about 0.7 of the letter size.
        assert!((0.11..0.18).contains(&white), "{w}x{h}: {white}");
    }
}
