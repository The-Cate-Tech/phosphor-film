// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The project: what is on the timeline. Plain data, saved as JSON
//! (`.pfilm`). The GES timeline is rebuilt from this, never the other way
//! round, so every edit is a small, testable function on this struct
//! (see `edit.rs`) and the command bus can drive the same functions.

use crate::captions::{Caption, CaptionStyle};
use crate::desqueeze::Desqueeze;
use crate::fx::ClipFx;
use crate::grade::GradeParams;
use crate::titles::TitleSpec;
use serde::{Deserialize, Serialize};

pub const FILE_VERSION: u32 = 1;
pub const MAX_AUDIO_TRACKS: usize = 4;
pub const MAX_OVERLAYS: usize = 2;
/// Smallest clip length an edit may leave behind (one frame at 120 fps).
pub const MIN_LEN: f64 = 1.0 / 120.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrackRef {
    Video,
    Audio(u8),
    Narration,
    /// Over the main video: labels, logos, picture-in-picture, green screen.
    Overlay(u8),
}

impl TrackRef {
    pub fn label(self) -> String {
        match self {
            TrackRef::Video => "Video".into(),
            TrackRef::Audio(i) => format!("Audio {}", i + 1),
            TrackRef::Narration => "Narration".into(),
            TrackRef::Overlay(i) => format!("Overlay {}", i + 1),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClipKind {
    /// A video or audio file.
    Media {
        path: String,
        has_video: bool,
        has_audio: bool,
        src_w: u32,
        src_h: u32,
        /// Length of the whole source file, seconds.
        src_duration: f64,
    },
    /// A still picture. Its length is whatever the user stretches it to.
    Image {
        path: String,
        src_w: u32,
        src_h: u32,
    },
    /// A title card or credits roll.
    Title(TitleSpec),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: u64,
    pub kind: ClipKind,
    /// Where it starts on the timeline, seconds.
    pub start: f64,
    /// Where in the source it starts, seconds.
    pub inpoint: f64,
    pub duration: f64,
    #[serde(default)]
    pub grade: GradeParams,
    #[serde(default)]
    pub desqueeze: Desqueeze,
    /// Linear gain for this clip's sound, 0..=2.
    #[serde(default = "one")]
    pub volume: f64,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub fx: ClipFx,
}

fn one() -> f64 {
    1.0
}

impl Clip {
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }

    pub fn name(&self) -> String {
        match &self.kind {
            ClipKind::Media { path, .. } | ClipKind::Image { path, .. } => {
                std::path::Path::new(path)
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.clone())
            }
            ClipKind::Title(t) => {
                let first = t.text.lines().next().unwrap_or("").trim();
                if first.is_empty() {
                    "Title".into()
                } else {
                    first.to_string()
                }
            }
        }
    }

    /// A plain clip: no grade, no effects, normal volume.
    pub fn new(kind: ClipKind, start: f64, duration: f64) -> Clip {
        Clip {
            id: 0,
            kind,
            start,
            inpoint: 0.0,
            duration,
            grade: Default::default(),
            desqueeze: Default::default(),
            volume: 1.0,
            muted: false,
            fx: Default::default(),
        }
    }

    /// Playback speed (only files have one).
    pub fn speed(&self) -> f64 {
        match self.kind {
            ClipKind::Media { .. } => self
                .fx
                .speed
                .clamp(crate::fx::MIN_SPEED, crate::fx::MAX_SPEED),
            _ => 1.0,
        }
    }

    pub fn is_image(&self) -> bool {
        matches!(self.kind, ClipKind::Image { .. })
    }

    /// Something filmed or photographed (not a title, not sound alone).
    pub fn has_picture(&self) -> bool {
        match &self.kind {
            ClipKind::Media { has_video, .. } => *has_video,
            ClipKind::Image { .. } => true,
            ClipKind::Title(_) => false,
        }
    }

    pub fn is_title(&self) -> bool {
        matches!(self.kind, ClipKind::Title(_))
    }

    /// Longest this clip may become (sources can't play past their end;
    /// images and titles can be any length).
    pub fn max_duration(&self) -> f64 {
        match &self.kind {
            ClipKind::Media { src_duration, .. } => {
                ((src_duration - self.inpoint) / self.speed()).max(MIN_LEN)
            }
            _ => f64::INFINITY,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub name: String,
    pub clips: Vec<Clip>,
    #[serde(default = "one")]
    pub volume: f64,
    #[serde(default)]
    pub muted: bool,
}

impl Track {
    pub fn new(name: &str) -> Track {
        Track {
            name: name.into(),
            clips: Vec::new(),
            volume: 1.0,
            muted: false,
        }
    }

    pub fn sort(&mut self) {
        self.clips.sort_by(|a, b| {
            a.start
                .partial_cmp(&b.start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }

    pub fn end(&self) -> f64 {
        self.clips.iter().map(|c| c.end()).fold(0.0, f64::max)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub fps_num: i32,
    pub fps_den: i32,
}

impl Default for Canvas {
    fn default() -> Self {
        Canvas {
            width: 3840,
            height: 2160,
            fps_num: 24000,
            fps_den: 1001,
        }
    }
}

/// Film shapes by name. Sizes are working sizes; the export picks its own.
pub const SHAPES: &[(&str, u32, u32)] = &[
    ("Widescreen 16:9 (YouTube, TV)", 3840, 2160),
    ("Vertical 9:16 (Shorts, Reels)", 2160, 3840),
    ("Square 1:1", 2160, 2160),
    ("Portrait 4:5", 1728, 2160),
    ("Classic 4:3", 2880, 2160),
    ("Cinema 1.85:1", 3996, 2160),
    ("Cinema 2.39:1", 3840, 1606),
    ("Ultrawide 21:9", 3840, 1646),
];

impl Project {
    /// None = follow the first clip again.
    pub fn set_shape(&mut self, size: Option<(u32, u32)>) {
        match size {
            Some((w, h)) => {
                self.canvas.width = (w.clamp(64, 8192) / 2) * 2;
                self.canvas.height = (h.clamp(64, 8192) / 2) * 2;
                self.canvas_auto = false;
            }
            None => {
                self.canvas_auto = true;
                crate::anamorphic::follow_canvas(self);
            }
        }
    }

    pub fn is_vertical(&self) -> bool {
        self.canvas.height > self.canvas.width
    }
}

impl Canvas {
    pub fn fps(&self) -> f64 {
        self.fps_num as f64 / self.fps_den as f64
    }

    pub fn frame(&self) -> f64 {
        1.0 / self.fps()
    }

    /// Snap a time to the nearest frame boundary.
    pub fn snap(&self, t: f64) -> f64 {
        let f = self.frame();
        (t / f).round() * f
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub file_version: u32,
    pub name: String,
    pub canvas: Canvas,
    /// True while the film's shape follows the first video clip (after
    /// desqueeze). Choosing a shape yourself sets it false.
    #[serde(default = "yes")]
    pub canvas_auto: bool,
    /// Project lens: new video clips arrive with this desqueeze.
    #[serde(default)]
    pub lens: Option<Desqueeze>,
    pub video: Track,
    pub audio: Vec<Track>,
    pub narration: Track,
    #[serde(default = "overlays")]
    pub overlay: Vec<Track>,
    #[serde(default)]
    pub captions: Vec<Caption>,
    #[serde(default)]
    pub caption_style: CaptionStyle,
    next_id: u64,
}

fn overlays() -> Vec<Track> {
    (0..MAX_OVERLAYS)
        .map(|i| Track::new(&format!("Overlay {}", i + 1)))
        .collect()
}

fn yes() -> bool {
    true
}

impl Default for Project {
    fn default() -> Self {
        Project {
            file_version: FILE_VERSION,
            name: "Untitled film".into(),
            canvas: Canvas::default(),
            canvas_auto: true,
            lens: None,
            video: Track::new("Video"),
            audio: (0..MAX_AUDIO_TRACKS)
                .map(|i| Track::new(&format!("Audio {}", i + 1)))
                .collect(),
            narration: Track::new("Narration"),
            overlay: overlays(),
            captions: Vec::new(),
            caption_style: CaptionStyle::default(),
            next_id: 1,
        }
    }
}

impl Project {
    pub fn new_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn track(&self, t: TrackRef) -> &Track {
        match t {
            TrackRef::Video => &self.video,
            TrackRef::Audio(i) => &self.audio[i as usize],
            TrackRef::Narration => &self.narration,
            TrackRef::Overlay(i) => &self.overlay[i as usize],
        }
    }

    pub fn track_mut(&mut self, t: TrackRef) -> &mut Track {
        match t {
            TrackRef::Video => &mut self.video,
            TrackRef::Audio(i) => &mut self.audio[i as usize],
            TrackRef::Narration => &mut self.narration,
            TrackRef::Overlay(i) => &mut self.overlay[i as usize],
        }
    }

    pub fn all_tracks() -> Vec<TrackRef> {
        // Top of the picture first: this is also the layer order.
        let mut v: Vec<TrackRef> = (0..MAX_OVERLAYS as u8)
            .rev()
            .map(TrackRef::Overlay)
            .collect();
        v.push(TrackRef::Video);
        v.extend((0..MAX_AUDIO_TRACKS as u8).map(TrackRef::Audio));
        v.push(TrackRef::Narration);
        v
    }

    pub fn duration(&self) -> f64 {
        Project::all_tracks()
            .into_iter()
            .map(|t| self.track(t).end())
            .fold(0.0, f64::max)
    }

    pub fn all_clips(&self) -> impl Iterator<Item = (TrackRef, &Clip)> {
        Project::all_tracks()
            .into_iter()
            .flat_map(move |t| self.track(t).clips.iter().map(move |c| (t, c)))
    }

    /// Hand every clip to `f` to change.
    pub fn each_clip_mut(&mut self, mut f: impl FnMut(&mut Clip)) {
        for t in Project::all_tracks() {
            for c in self.track_mut(t).clips.iter_mut() {
                f(c);
            }
        }
    }

    pub fn find(&self, id: u64) -> Option<(TrackRef, &Clip)> {
        for t in Project::all_tracks() {
            if let Some(c) = self.track(t).clips.iter().find(|c| c.id == id) {
                return Some((t, c));
            }
        }
        None
    }

    pub fn find_mut(&mut self, id: u64) -> Option<(TrackRef, &mut Clip)> {
        let t = Project::all_tracks()
            .into_iter()
            .find(|&t| self.track(t).clips.iter().any(|c| c.id == id))?;
        let c = self.track_mut(t).clips.iter_mut().find(|c| c.id == id)?;
        Some((t, c))
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("pfilm.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(tmp, path)
    }

    pub fn load(path: &std::path::Path) -> Result<Project, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut p: Project = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        crate::edit::whole_frames(&mut p);
        if p.file_version > FILE_VERSION {
            return Err(format!(
                "this project was saved by a newer Phosphor Film (file version {})",
                p.file_version
            ));
        }
        Ok(p)
    }
}
