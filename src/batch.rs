// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2027 Dennis Walter Godowsky
//! Desqueeze a folder: turn a card of anamorphic clips into normal-looking
//! files in one go, for another editor, for a client, or just to watch.
//! Each file is a one-clip film exported the usual way, so the result is
//! exactly what the timeline would have shown (docs/DECISIONS.md D56).

use crate::camera::Camera;
use crate::desqueeze::Desqueeze;
use crate::export::Preset;
use crate::project::{Clip, ClipKind, Project, TrackRef};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Where the results go, inside the folder of clips.
pub const OUT_DIR: &str = "Desqueezed";
const MARK: &str = "_desqueezed";

/// The two ways to save, in the words the window uses.
pub const FORMATS: [(&str, Preset); 2] = [
    ("Plays everywhere (MP4, H.264)", Preset::Web),
    (
        "Best quality (MKV, HEVC 10-bit)",
        Preset::Jellyfin { hevc: true },
    ),
];

/// The videos in a folder (not its sub-folders), in name order. Files this
/// tool made earlier are left out, so a second run doesn't redo them.
pub fn videos_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.retain(|p| {
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned());
        p.is_file()
            && crate::library::VIDEO_EXTS.contains(&ext.as_str())
            && !stem.is_some_and(|s| s.ends_with(MARK) || s.starts_with('.'))
    });
    v.sort();
    v
}

/// A name for the result that never replaces a file that's already there.
pub fn out_path(out_dir: &Path, src: &Path, ext: &str) -> PathBuf {
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "clip".into());
    let mut p = out_dir.join(format!("{stem}{MARK}.{ext}"));
    let mut n = 2;
    while p.exists() {
        p = out_dir.join(format!("{stem}{MARK}-{n}.{ext}"));
        n += 1;
    }
    p
}

/// Frames a second as the fraction cameras really use.
pub fn frame_rate(fps: f64) -> (i32, i32) {
    const RATES: [(i32, i32); 9] = [
        (24000, 1001),
        (24, 1),
        (25, 1),
        (30000, 1001),
        (30, 1),
        (48, 1),
        (50, 1),
        (60000, 1001),
        (60, 1),
    ];
    RATES
        .into_iter()
        .find(|(n, d)| (*n as f64 / *d as f64 - fps).abs() < 0.005)
        .unwrap_or(((fps.clamp(1.0, 240.0) * 1000.0).round() as i32, 1000))
}

/// A film of just this clip, whole, at its own desqueezed size and speed.
pub fn film_for(
    path: &Path,
    info: &crate::media::MediaInfo,
    lens: &Desqueeze,
    camera: Camera,
) -> Result<Project, String> {
    let v = info.video.as_ref().ok_or("this file has no picture")?;
    let mut p = Project::default();
    let mut c = Clip::new(
        ClipKind::Media {
            path: path.display().to_string(),
            has_video: true,
            has_audio: info.audio_streams > 0,
            src_w: v.width,
            src_h: v.height,
            src_duration: info.duration,
        },
        0.0,
        info.duration,
    );
    c.desqueeze = lens.clone();
    c.grade.camera = camera;
    let (n, d) = frame_rate(if v.fps > 0.0 { v.fps } else { 24.0 });
    p.canvas.fps_num = n;
    p.canvas.fps_den = d;
    p.canvas_auto = true;
    crate::edit::add_clip(&mut p, TrackRef::Video, c, 0.0);
    crate::anamorphic::follow_canvas(&mut p);
    Ok(p)
}

/// Desqueeze one file into `out_dir`. `progress` gets 0..1.
#[allow(clippy::too_many_arguments)]
pub fn run_one(
    path: &Path,
    lens: &Desqueeze,
    camera: Camera,
    preset: Preset,
    out_dir: &Path,
    gpu_grade: bool,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f64),
) -> Result<PathBuf, String> {
    use gst::prelude::*;
    let info = crate::media::probe(path)?;
    let film = film_for(path, &info, lens, camera)?;
    let plan = crate::export::plan(
        preset,
        film.duration(),
        film.canvas.width,
        film.canvas.height,
        &crate::codecs::available_factories(),
    )?;
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let out = out_path(out_dir, path, plan.extension);
    let eng = crate::timeline::render(&film, &plan, &out, gpu_grade)?;
    if eng.pipeline.set_state(gst::State::Playing).is_err() {
        eng.discard();
        return Err("the export didn't start".into());
    }
    let bus = eng.pipeline.bus().ok_or("no bus")?;
    let total = film.duration().max(0.001);
    loop {
        if cancel.load(Ordering::Relaxed) {
            eng.discard();
            return Err("stopped".into());
        }
        if let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(200)) {
            match msg.view() {
                gst::MessageView::Eos(_) => break,
                gst::MessageView::Error(e) => {
                    eng.discard();
                    return Err(e.error().to_string());
                }
                _ => {}
            }
        }
        if let Some(pos) = eng.position() {
            progress((pos / total).clamp(0.0, 1.0));
        }
    }
    eng.finish()?;
    // A short clip on a fast computer can be done before the first look.
    progress(1.0);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_videos_and_skips_its_own_results() {
        let d = std::env::temp_dir().join(format!("pf-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        for n in [
            "P1000002.MOV",
            "P1000001.mov",
            "notes.txt",
            "still.jpg",
            "P1000001_desqueezed.mp4",
            ".hidden.mp4",
            "sub/deep.mp4",
        ] {
            std::fs::write(d.join(n), b"x").unwrap();
        }
        let names: Vec<String> = videos_in(&d)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["P1000001.mov", "P1000002.MOV"]);
        // Results never replace anything.
        let a = out_path(&d, &d.join("P1000001.mov"), "mp4");
        assert_eq!(a.file_name().unwrap(), "P1000001_desqueezed-2.mp4");
        let b = out_path(&d.join(OUT_DIR), &d.join("P1000002.MOV"), "mkv");
        assert_eq!(b, d.join("Desqueezed/P1000002_desqueezed.mkv"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn frame_rates_are_the_cameras_own() {
        assert_eq!(frame_rate(23.976), (24000, 1001));
        assert_eq!(frame_rate(23.976_023_98), (24000, 1001));
        assert_eq!(frame_rate(24.0), (24, 1));
        assert_eq!(frame_rate(29.97), (30000, 1001));
        assert_eq!(frame_rate(59.94), (60000, 1001));
        assert_eq!(frame_rate(50.0), (50, 1));
        assert_eq!(frame_rate(12.5), (12500, 1000));
    }

    #[test]
    fn the_film_is_the_clip_desqueezed() {
        let info = crate::media::MediaInfo {
            duration: 7.5,
            video: Some(crate::media::VideoInfo {
                width: 5952,
                height: 3968,
                fps: 23.976,
                ..Default::default()
            }),
            audio_streams: 1,
            ..Default::default()
        };
        let lens = Desqueeze {
            factor: 1.6,
            ..Default::default()
        };
        let p = film_for(Path::new("/x/P1.MOV"), &info, &lens, Camera::VLog).unwrap();
        // 3:2 open gate through a 1.6x lens is 2.4:1.
        let shape = p.canvas.width as f64 / p.canvas.height as f64;
        assert!(
            (shape - 2.4).abs() < 0.01,
            "{}x{}",
            p.canvas.width,
            p.canvas.height
        );
        assert_eq!((p.canvas.fps_num, p.canvas.fps_den), (24000, 1001));
        assert!((p.duration() - 7.5).abs() < 0.05);
        let c = &p.video.clips[0];
        assert_eq!(c.grade.camera, Camera::VLog);
        assert!((c.desqueeze.factor - 1.6).abs() < 1e-9);
        // Sound alone can't be desqueezed.
        let sound = crate::media::MediaInfo::default();
        assert!(film_for(Path::new("/x/a.wav"), &sound, &lens, Camera::Normal).is_err());
    }
}
