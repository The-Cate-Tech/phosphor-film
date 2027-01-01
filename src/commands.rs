// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The command bus: the hook for Phosphor and GGUF models.
//!
//! Every button in Film that changes the project goes through a `Command`.
//! The same commands can arrive as JSON, one per line, over a Unix socket at
//! `$XDG_RUNTIME_DIR/phosphor-film.sock`, or from the terminal with
//! `phosphor-film --cmd '<json>'`. So whatever a person can do with the
//! mouse, Phosphor can ask for in words once a model turns those words into
//! one of these lines. docs/COMMANDS.md is the reference; `list_commands`
//! returns it machine-readably for a model's prompt.
//!
//! Privacy and safety: the socket is OFF until you switch it on in
//! Preferences, it is created with owner-only permissions (0600) and it
//! only ever listens locally. Nothing is sent anywhere.

use crate::edit::Scope;
use crate::export::{Preset, Size};
use crate::project::TrackRef;
use crate::titles::{Animation, TitleKind};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    Ping,
    ListCommands,
    Status,
    Play,
    Pause,
    Seek {
        t: f64,
    },
    AddMedia {
        path: String,
        #[serde(default)]
        track: Option<TrackRef>,
        #[serde(default)]
        at: Option<f64>,
    },
    Cut {
        a: f64,
        b: f64,
        #[serde(default = "all")]
        scope: Scope,
    },
    Copy {
        a: f64,
        b: f64,
        #[serde(default = "all")]
        scope: Scope,
    },
    Delete {
        a: f64,
        b: f64,
        #[serde(default = "all")]
        scope: Scope,
    },
    Paste {
        at: f64,
    },
    Split {
        t: f64,
    },
    SetDuration {
        id: u64,
        seconds: f64,
    },
    Grade {
        id: u64,
        #[serde(default)]
        temperature: Option<f32>,
        #[serde(default)]
        tint: Option<f32>,
        #[serde(default)]
        brightness: Option<f32>,
        #[serde(default)]
        shadows: Option<f32>,
        #[serde(default)]
        highlights: Option<f32>,
        #[serde(default)]
        contrast: Option<f32>,
        #[serde(default)]
        saturation: Option<f32>,
        #[serde(default)]
        style: Option<crate::grade::Style>,
        /// What the camera recorded: normal, v_log, hlg or s_log3.
        #[serde(default)]
        camera: Option<crate::camera::Camera>,
    },
    /// Play a clip, or a stretch of the film, faster or slower.
    Speed {
        #[serde(default)]
        id: Option<u64>,
        #[serde(default)]
        a: Option<f64>,
        #[serde(default)]
        b: Option<f64>,
        speed: f64,
    },
    Transition {
        id: u64,
        /// null removes it.
        kind: Option<crate::fx::TransitionKind>,
        #[serde(default = "one_second")]
        seconds: f64,
    },
    /// Change any of a clip's effects; names as in the project file.
    Fx {
        id: u64,
        set: serde_json::Map<String, serde_json::Value>,
    },
    Volume {
        id: u64,
        #[serde(default)]
        volume: Option<f64>,
        #[serde(default)]
        muted: Option<bool>,
    },
    GreenScreen {
        id: u64,
        #[serde(default = "yes")]
        on: bool,
    },
    MoveScene {
        id: u64,
        to: f64,
    },
    CloseGaps,
    /// Size in pixels, or neither to follow the footage.
    Shape {
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
    },
    #[serde(rename = "caption.add")]
    CaptionAdd {
        start: f64,
        end: f64,
        text: String,
    },
    #[serde(rename = "caption.clear")]
    CaptionClear,
    Lut {
        id: u64,
        /// Path to .cube/.lut, or null to remove.
        path: Option<String>,
        #[serde(default)]
        strength: Option<f32>,
    },
    Desqueeze {
        id: u64,
        factor: f64,
        #[serde(default)]
        lens_coverage: Option<crate::desqueeze::Coverage>,
        #[serde(default)]
        footage_area: Option<crate::desqueeze::Coverage>,
        #[serde(default)]
        crop_to_aspect: Option<f64>,
    },
    DesqueezeAll {
        factor: f64,
        #[serde(default)]
        lens_coverage: Option<crate::desqueeze::Coverage>,
        #[serde(default)]
        footage_area: Option<crate::desqueeze::Coverage>,
    },
    SyncAudio {
        reference: u64,
        other: u64,
    },
    #[serde(rename = "title.add")]
    TitleAdd {
        text: String,
        #[serde(default)]
        kind: Option<TitleKind>,
        #[serde(default)]
        font: Option<String>,
        #[serde(default)]
        at: Option<f64>,
        #[serde(default)]
        seconds: Option<f64>,
        #[serde(default)]
        animation: Option<Animation>,
        /// True: over the picture, see-through. False: a card of its own.
        #[serde(default)]
        over: bool,
    },
    #[serde(rename = "title.edit")]
    TitleEdit {
        id: u64,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        font: Option<String>,
        #[serde(default)]
        size: Option<f64>,
    },
    #[serde(rename = "title.animate")]
    TitleAnimate {
        id: u64,
        animation: Animation,
    },
    Export {
        path: String,
        preset: Preset,
        /// Anamorphic: store squeezed pixels with an aspect flag.
        #[serde(default)]
        keep_pixels: bool,
        #[serde(default)]
        size: Option<Size>,
        /// Frames a second as [top, bottom], e.g. [24000,1001].
        #[serde(default)]
        fps: Option<(i32, i32)>,
        #[serde(default)]
        srt: bool,
    },
    Save {
        path: String,
    },
    Open {
        path: String,
    },
    Undo,
}

fn yes() -> bool {
    true
}

fn one_second() -> f64 {
    1.0
}

/// Things the assistant may propose. Nothing that opens, saves or writes
/// files, plays, or reads the library: those stay with the person.
const PROPOSABLE: &[&str] = &[
    "cut",
    "delete",
    "split",
    "set_duration",
    "grade",
    "speed",
    "transition",
    "fx",
    "volume",
    "green_screen",
    "move_scene",
    "close_gaps",
    "shape",
    "caption.add",
    "caption.clear",
    "title.add",
    "title.edit",
    "title.animate",
];

pub fn proposable(name: &str) -> bool {
    PROPOSABLE.contains(&name)
}

impl Command {
    /// `describe`, with the clips called by name instead of number.
    pub fn describe_for(&self, p: &crate::project::Project) -> String {
        let s = self.describe();
        for word in ["clip ", "scene ", "title "] {
            let Some(i) = s.find(word) else { continue };
            let at = i + word.len();
            let n: String = s[at..].chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Some((_, c)) = n.parse().ok().and_then(|id| p.find(id)) {
                return format!("{}“{}”{}", &s[..i], c.name(), &s[at + n.len()..]);
            }
        }
        s
    }

    /// What it will do, in words, for the assistant's Apply list.
    pub fn describe(&self) -> String {
        use Command::*;
        match self {
            Cut { a, b, .. } | Delete { a, b, .. } => format!("Take out {a:.1} s to {b:.1} s"),
            Split { t } => format!("Split at {t:.1} s"),
            SetDuration { id, seconds } => format!("Make clip {id} {seconds:.1} s long"),
            Grade { id, .. } => format!("Change the look of clip {id}"),
            Speed {
                id: Some(id),
                speed,
                ..
            } => format!("Play clip {id} at {speed}x speed"),
            Speed {
                a: Some(a),
                b: Some(b),
                speed,
                ..
            } => {
                format!("Play {a:.1} s to {b:.1} s at {speed}x speed")
            }
            Transition {
                id, kind: Some(k), ..
            } => format!("{} into clip {id}", k.label()),
            Transition { id, .. } => format!("Take the transition off clip {id}"),
            Fx { id, set } => format!(
                "Effects on clip {id}: {}",
                set.keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
                    .replace('_', " ")
            ),
            Volume {
                id,
                muted: Some(true),
                ..
            } => format!("Mute clip {id}"),
            Volume {
                id,
                volume: Some(v),
                ..
            } => format!("Volume of clip {id} to {:.0}%", v * 100.0),
            GreenScreen { id, on } => {
                format!(
                    "Green screen {} for clip {id}",
                    if *on { "on" } else { "off" }
                )
            }
            MoveScene { id, to } => format!("Move scene {id} to {to:.1} s"),
            CloseGaps => "Close the empty spaces".into(),
            Shape {
                width: Some(w),
                height: Some(h),
            } => format!("Make the film {w}×{h}"),
            Shape { .. } => "Let the film follow the footage's shape".into(),
            CaptionAdd { start, text, .. } => format!("Caption at {start:.1} s: “{text}”"),
            CaptionClear => "Remove every caption".into(),
            TitleAdd { text, .. } => format!("Add the title “{}”", text.replace('\n', " / ")),
            TitleEdit { id, .. } => format!("Change title {id}"),
            TitleAnimate { id, animation } => format!("Animate title {id}: {}", animation.label()),
            _ => "Something else".into(),
        }
    }
}

/// Run a command that only changes the project. None = it isn't one of those
/// (playback, files, clipboard): the window handles it. Buttons, Phosphor
/// and the assistant's Apply all end up here.
pub fn apply(
    p: &mut crate::project::Project,
    c: &Command,
    playhead: f64,
) -> Option<Result<serde_json::Value, String>> {
    use crate::project::{Clip, ClipKind};
    use serde_json::json;
    fn clip(p: &mut crate::project::Project, id: u64) -> Result<&mut Clip, String> {
        p.find_mut(id)
            .map(|x| x.1)
            .ok_or(format!("no clip with id {id}"))
    }
    fn time(t: f64) -> Result<f64, String> {
        if t.is_finite() && (0.0..=360_000.0).contains(&t) {
            Ok(t)
        } else {
            Err("that isn't a time in the film".into())
        }
    }
    fn title(
        p: &mut crate::project::Project,
        id: u64,
    ) -> Result<&mut crate::titles::TitleSpec, String> {
        match &mut clip(p, id)?.kind {
            ClipKind::Title(t) => Ok(t),
            _ => Err("no title with that id".into()),
        }
    }
    let r = (|| -> Result<serde_json::Value, String> {
        Ok(match c.clone() {
            Command::Delete { a, b, scope } => {
                crate::edit::delete_range(p, time(a)?, time(b)?, scope);
                json!(null)
            }
            Command::Split { t } => {
                crate::edit::split_at(p, time(t)?, Scope::All);
                json!(null)
            }
            Command::SetDuration { id, seconds } => {
                json!(crate::edit::set_duration(p, id, time(seconds)?)?)
            }
            Command::Grade {
                id,
                temperature,
                tint,
                brightness,
                shadows,
                highlights,
                contrast,
                saturation,
                style,
                camera,
            } => {
                let g = &mut clip(p, id)?.grade;
                for (v, to) in [
                    (temperature, &mut g.temperature),
                    (tint, &mut g.tint),
                    (brightness, &mut g.brightness),
                    (shadows, &mut g.shadows),
                    (highlights, &mut g.highlights),
                    (contrast, &mut g.contrast),
                    (saturation, &mut g.saturation),
                ] {
                    if let Some(v) = v.filter(|v| v.is_finite()) {
                        *to = v;
                    }
                }
                if let Some(s) = style {
                    g.style = s;
                }
                if let Some(c) = camera {
                    g.camera = c;
                }
                *g = g.clone().clamped();
                json!(null)
            }
            Command::Lut { id, path, strength } => {
                if let Some(f) = &path {
                    crate::lut::load(std::path::Path::new(f)).map_err(|e| e.to_string())?;
                }
                let g = &mut clip(p, id)?.grade;
                g.lut = path;
                if let Some(s) = strength.filter(|s| s.is_finite()) {
                    g.lut_strength = s.clamp(0.0, 1.0);
                }
                json!(null)
            }
            Command::Speed { id, a, b, speed } => match (id, a, b) {
                (Some(id), _, _) => json!(crate::edit::set_speed(p, id, speed)?),
                (None, Some(a), Some(b)) => {
                    json!(crate::edit::set_speed_range(p, time(a)?, time(b)?, speed)?)
                }
                _ => return Err("say which clip (id) or which stretch (a and b)".into()),
            },
            Command::Transition { id, kind, seconds } => {
                json!(crate::edit::set_transition(p, id, kind, time(seconds)?)?)
            }
            Command::Fx { id, set } => {
                // Speed and transitions change the film's timing: those have
                // commands of their own.
                for k in ["speed", "transition"] {
                    if set.contains_key(k) {
                        return Err(format!("use the {k} command for that"));
                    }
                }
                let c = clip(p, id)?;
                let mut v = serde_json::to_value(&c.fx).map_err(|e| e.to_string())?;
                for (k, new) in set {
                    match (v.get_mut(&k), new) {
                        (None, _) => return Err(format!("there's no effect called {k}")),
                        // {"spatial": {"vhs": 50}} keeps the other settings.
                        (Some(serde_json::Value::Object(old)), serde_json::Value::Object(n)) => {
                            for (k2, x) in n {
                                old.insert(k2, x);
                            }
                        }
                        (Some(old), n) => *old = n,
                    }
                }
                c.fx = serde_json::from_value::<crate::fx::ClipFx>(v)
                    .map_err(|e| format!("that setting doesn't fit: {e}"))?
                    .clamped();
                json!(null)
            }
            Command::Volume { id, volume, muted } => {
                let c = clip(p, id)?;
                if let Some(v) = volume.filter(|v| v.is_finite()) {
                    c.volume = v.clamp(0.0, 2.0);
                }
                if let Some(m) = muted {
                    c.muted = m;
                }
                json!(null)
            }
            Command::GreenScreen { id, on } => {
                let c = clip(p, id)?;
                c.grade.key = if on { Some(find_screen(c)?) } else { None };
                json!(c.grade.key)
            }
            Command::MoveScene { id, to } => {
                crate::edit::move_scene(p, id, time(to)?)?;
                json!(null)
            }
            Command::CloseGaps => json!(crate::edit::close_gaps(p)),
            Command::Shape { width, height } => {
                match (width, height) {
                    (Some(w), Some(h)) => p.set_shape(Some((w, h))),
                    (None, None) => p.set_shape(None),
                    _ => return Err("give both width and height, or neither".into()),
                }
                json!([p.canvas.width, p.canvas.height])
            }
            Command::CaptionAdd { start, end, text } => {
                let (start, end) = (time(start)?, time(end)?);
                if end <= start || text.trim().is_empty() {
                    return Err("a caption needs words and an end after its start".into());
                }
                p.captions
                    .push(crate::captions::Caption { start, end, text });
                p.captions.sort_by(|a, b| a.start.total_cmp(&b.start));
                json!(null)
            }
            Command::CaptionClear => {
                p.captions.clear();
                json!(null)
            }
            Command::Desqueeze {
                id,
                factor,
                lens_coverage,
                footage_area,
                crop_to_aspect,
            } => {
                squeeze_ok(factor)?;
                let d = &mut clip(p, id)?.desqueeze;
                d.factor = factor;
                if let Some(v) = lens_coverage {
                    d.lens_coverage = v;
                }
                if let Some(v) = footage_area {
                    d.footage_area = v;
                }
                d.crop_to_aspect = crop_to_aspect.filter(|a| (0.3..=5.0).contains(a));
                json!(null)
            }
            Command::DesqueezeAll {
                factor,
                lens_coverage,
                footage_area,
            } => {
                squeeze_ok(factor)?;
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
                p.lens = (factor > 1.0).then_some(d);
                json!({ "clips": n })
            }
            Command::TitleAdd {
                text,
                kind,
                font,
                at,
                seconds,
                animation,
                over,
            } => {
                let mut spec = match kind {
                    Some(TitleKind::Credits) => crate::titles::TitleSpec::credits(&text),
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
                if over {
                    spec.background = 0;
                }
                let at = time(at.unwrap_or(playhead))?;
                let secs = time(seconds.unwrap_or(5.0))?.max(0.2);
                let track = if over {
                    TrackRef::Overlay(0)
                } else {
                    TrackRef::Video
                };
                let id =
                    crate::edit::add_clip(p, track, Clip::new(ClipKind::Title(spec), at, secs), at);
                json!({ "id": id })
            }
            Command::TitleEdit {
                id,
                text,
                font,
                size,
            } => {
                let t = title(p, id)?;
                if let Some(v) = text {
                    t.text = v;
                }
                if let Some(v) = font {
                    t.font_family = v;
                }
                if let Some(v) = size.filter(|v| v.is_finite()) {
                    t.size = v.clamp(0.02, 0.3);
                }
                json!(null)
            }
            Command::TitleAnimate { id, animation } => {
                title(p, id)?.animation = animation;
                json!(null)
            }
            _ => return Err(NOT_AN_EDIT.into()),
        })
    })();
    match r {
        Err(e) if e == NOT_AN_EDIT => None,
        r => Some(r),
    }
}

const NOT_AN_EDIT: &str = "\0not an edit";

fn squeeze_ok(f: f64) -> Result<(), String> {
    use crate::desqueeze::{MAX_FACTOR, MIN_FACTOR};
    if f == 1.0 || (MIN_FACTOR..=MAX_FACTOR).contains(&f) {
        Ok(())
    } else {
        Err("factor must be 1.0 (off) or 1.01 to 3.00".into())
    }
}

/// Look at the clip's own frames for the colour of its screen.
pub fn find_screen(c: &crate::project::Clip) -> Result<crate::grade::ChromaKey, String> {
    use crate::project::ClipKind;
    let (path, times) = match &c.kind {
        ClipKind::Media {
            path,
            has_video: true,
            ..
        } => {
            let len = c.duration * c.speed();
            (path, vec![c.inpoint + len * 0.1, c.inpoint + len * 0.5])
        }
        ClipKind::Image { path, .. } => (path, vec![0.0]),
        _ => return Err("only videos and pictures have a green screen".into()),
    };
    let mut why = None;
    for t in times {
        match crate::media::frame_at(std::path::Path::new(path), t, 320) {
            Ok(f) => {
                if let Some(color) = crate::grade::ChromaKey::detect(&f.rgb) {
                    return Ok(crate::grade::ChromaKey {
                        color,
                        ..Default::default()
                    });
                }
            }
            Err(e) => why = Some(e),
        }
    }
    Err(why.unwrap_or(
        "Film couldn't find a green or blue screen around the edges of this clip. Light it evenly, or pick the colour yourself."
            .into(),
    ))
}

fn all() -> Scope {
    Scope::All
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Reply {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "serde_json::Value::is_null", default)]
    pub data: serde_json::Value,
}

impl Reply {
    pub fn ok(data: serde_json::Value) -> Reply {
        Reply {
            ok: true,
            error: None,
            data,
        }
    }
    pub fn err(e: impl Into<String>) -> Reply {
        Reply {
            ok: false,
            error: Some(e.into()),
            data: serde_json::Value::Null,
        }
    }
}

pub fn parse(line: &str) -> Result<Command, String> {
    serde_json::from_str(line.trim()).map_err(|e| format!("not a Phosphor Film command: {e}"))
}

/// Short machine-readable list for a model's prompt. Kept next to the enum
/// so it can't drift far; a test checks every example parses.
pub fn catalogue() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("ping", "Check Film is listening.", r#"{"cmd":"ping"}"#),
        ("list_commands", "This list.", r#"{"cmd":"list_commands"}"#),
        ("status", "Clips, length, playhead.", r#"{"cmd":"status"}"#),
        ("play", "Start playback.", r#"{"cmd":"play"}"#),
        ("pause", "Stop playback.", r#"{"cmd":"pause"}"#),
        (
            "seek",
            "Move the playhead (seconds).",
            r#"{"cmd":"seek","t":12.5}"#,
        ),
        (
            "add_media",
            "Add a video, audio or image file. Track and time are optional.",
            r#"{"cmd":"add_media","path":"/home/me/Videos/P1000123.MOV","track":"Video","at":0}"#,
        ),
        (
            "cut",
            "Cut a time range to the clipboard (all tracks unless scope says one).",
            r#"{"cmd":"cut","a":10,"b":14}"#,
        ),
        (
            "copy",
            "Copy a time range.",
            r#"{"cmd":"copy","a":10,"b":14,"scope":{"scope":"one","track":{"Audio":0}}}"#,
        ),
        (
            "delete",
            "Delete a time range and close the gap.",
            r#"{"cmd":"delete","a":3,"b":4.5}"#,
        ),
        (
            "paste",
            "Paste the clipboard at a time.",
            r#"{"cmd":"paste","at":30}"#,
        ),
        (
            "split",
            "Split clips at a time.",
            r#"{"cmd":"split","t":8}"#,
        ),
        (
            "set_duration",
            "Make a clip (e.g. a picture) longer or shorter.",
            r#"{"cmd":"set_duration","id":4,"seconds":6}"#,
        ),
        (
            "grade",
            "White balance, brightness (stops), shadows, highlights, contrast, saturation; style: none, black_white, sepia, vintage, cinema, cold; camera (what it was filmed in): normal, v_log, hlg, s_log3.",
            r#"{"cmd":"grade","id":2,"temperature":15,"brightness":0.3,"shadows":20}"#,
        ),
        (
            "speed",
            "Slow motion or fast forward for a clip (id) or a stretch (a to b), 0.1 to 8.",
            r#"{"cmd":"speed","a":3,"b":5,"speed":0.5}"#,
        ),
        (
            "transition",
            "Bring a clip in over the one before: crossfade, dip_black, slide_left, slide_up, push, zoom. null removes it.",
            r#"{"cmd":"transition","id":2,"kind":"crossfade","seconds":1}"#,
        ),
        (
            "fx",
            "Effects: fade_in, fade_out, sound_fade_in, sound_fade_out (seconds), crop [left,top,right,bottom] as shares, rotate (90/180/270), flip_h, flip_v, zoom, pos [x,y], opacity, motion (none, slow_zoom_in, slow_zoom_out, pulse, shake), spatial {blur, vhs, grain, vignette 0-100, flash}, remove_voice.",
            r#"{"cmd":"fx","id":2,"set":{"fade_in":1,"motion":"slow_zoom_in","spatial":{"vhs":60}}}"#,
        ),
        (
            "volume",
            "A clip's loudness (0 to 2) or mute.",
            r#"{"cmd":"volume","id":2,"volume":1.5}"#,
        ),
        (
            "green_screen",
            "Take the green or blue screen out of a clip.",
            r#"{"cmd":"green_screen","id":2,"on":true}"#,
        ),
        (
            "move_scene",
            "Put a scene somewhere else in the film.",
            r#"{"cmd":"move_scene","id":3,"to":0}"#,
        ),
        (
            "close_gaps",
            "Close every empty space between scenes.",
            r#"{"cmd":"close_gaps"}"#,
        ),
        (
            "shape",
            "The film's shape in pixels, e.g. 2160x3840 for Shorts.",
            r#"{"cmd":"shape","width":2160,"height":3840}"#,
        ),
        (
            "caption.add",
            "Add one caption.",
            r#"{"cmd":"caption.add","start":1,"end":3,"text":"Hello"}"#,
        ),
        (
            "caption.clear",
            "Remove every caption.",
            r#"{"cmd":"caption.clear"}"#,
        ),
        (
            "lut",
            "Apply a .cube/.lut to a clip (null path removes it).",
            r#"{"cmd":"lut","id":2,"path":"/home/me/LUTs/VLog_to_V709.cube","strength":1.0}"#,
        ),
        (
            "desqueeze_all",
            "Same anamorphic desqueeze on every video clip, and make it the project lens.",
            r#"{"cmd":"desqueeze_all","factor":1.33,"lens_coverage":"FullFrame","footage_area":"FullFrame"}"#,
        ),
        (
            "desqueeze",
            "Anamorphic desqueeze for a clip.",
            r#"{"cmd":"desqueeze","id":2,"factor":1.33,"lens_coverage":"Super35","footage_area":"Super35","crop_to_aspect":2.39}"#,
        ),
        (
            "sync_audio",
            "Line up an audio clip with a camera clip by their sound.",
            r#"{"cmd":"sync_audio","reference":2,"other":5}"#,
        ),
        (
            "title.add",
            "Add words: over the picture (over: true), as a card, or credits (kind: \"Credits\").",
            r#"{"cmd":"title.add","text":"Phosphor Film","font":"Inter","seconds":5,"animation":"rise","over":true}"#,
        ),
        (
            "title.edit",
            "Change a title's text, font or size.",
            r#"{"cmd":"title.edit","id":7,"text":"New words","font":"DejaVu Serif","size":0.1}"#,
        ),
        (
            "title.animate",
            "Animate a title: none, fade, rise, drift, drop.",
            r#"{"cmd":"title.animate","id":7,"animation":"fade"}"#,
        ),
        (
            "export",
            "Export with a preset: web, avi, gif, jellyfin, blu_ray_player, blu_ray_archive, sound.",
            r#"{"cmd":"export","path":"/home/me/Videos/film.mkv","preset":{"preset":"web"},"size":"1080p"}"#,
        ),
        (
            "save",
            "Save the project.",
            r#"{"cmd":"save","path":"/home/me/Videos/film.pfilm"}"#,
        ),
        (
            "open",
            "Open a project.",
            r#"{"cmd":"open","path":"/home/me/Videos/film.pfilm"}"#,
        ),
        ("undo", "Undo the last change.", r#"{"cmd":"undo"}"#),
    ]
}

pub fn socket_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("phosphor-film.sock")
}

/// A request handed to the GUI thread, with a way to answer it.
pub struct Request {
    pub command: Command,
    pub reply: mpsc::Sender<Reply>,
}

/// Start listening. Requests arrive on the returned receiver; the GUI polls
/// it on its main loop. Dropping the returned guard removes the socket.
pub struct Server {
    path: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub fn serve() -> std::io::Result<(Server, mpsc::Receiver<Request>)> {
    let path = socket_path();
    if path.exists() {
        // A live instance answers; a stale file is replaced.
        if UnixStream::connect(&path).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                "another Phosphor Film is already listening",
            ));
        }
        std::fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let (tx, rx) = mpsc::channel::<Request>();
    std::thread::Builder::new()
        .name("film-commands".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let tx = tx.clone();
                std::thread::spawn(move || handle(stream, tx));
            }
        })?;
    Ok((Server { path }, rx))
}

fn handle(stream: UnixStream, tx: mpsc::Sender<Request>) {
    let mut out = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match parse(&line) {
            Ok(command) => {
                let (rtx, rrx) = mpsc::channel();
                if tx
                    .send(Request {
                        command,
                        reply: rtx,
                    })
                    .is_err()
                {
                    Reply::err("Film is closing")
                } else {
                    rrx.recv_timeout(std::time::Duration::from_secs(600))
                        .unwrap_or_else(|_| Reply::err("Film didn't answer in time"))
                }
            }
            Err(e) => Reply::err(e),
        };
        let mut s = serde_json::to_string(&reply).unwrap_or_else(|_| "{\"ok\":false}".into());
        s.push('\n');
        if out.write_all(s.as_bytes()).is_err() {
            break;
        }
    }
}

/// Send one command to a running Film (used by `--cmd`).
pub fn send(json: &str) -> Result<Reply, String> {
    parse(json)?;
    let mut s = UnixStream::connect(socket_path()).map_err(|_| {
        "Phosphor Film isn't listening. Open Film and switch on \
         Preferences > Let Phosphor control Film."
            .to_string()
    })?;
    s.write_all(json.trim().as_bytes())
        .map_err(|e| e.to_string())?;
    s.write_all(b"\n").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalogue_example_parses() {
        for (name, _, ex) in catalogue() {
            let c = parse(ex).unwrap_or_else(|e| panic!("{name}: {e}"));
            let back = serde_json::to_value(&c).unwrap();
            assert_eq!(back["cmd"], name, "{name}");
        }
    }

    #[test]
    fn every_proposal_is_real_and_has_words() {
        let cat = catalogue();
        for name in PROPOSABLE {
            let ex = cat
                .iter()
                .find(|c| c.0 == *name)
                .unwrap_or_else(|| panic!("{name}"))
                .2;
            assert_ne!(parse(ex).unwrap().describe(), "Something else", "{name}");
        }
        let mut p = crate::project::Project::default();
        let c = crate::project::Clip::new(
            crate::project::ClipKind::Title(crate::titles::TitleSpec {
                text: "Hi".into(),
                ..Default::default()
            }),
            0.0,
            3.0,
        );
        let id = crate::edit::add_clip(&mut p, TrackRef::Video, c, 0.0);
        let v = parse(&format!(r#"{{"cmd":"volume","id":{id},"volume":1.5}}"#)).unwrap();
        assert_eq!(v.describe_for(&p), "Volume of “Hi” to 150%");
        for bad in ["export", "save", "open", "add_media", "lut", "undo"] {
            assert!(!proposable(bad), "{bad}");
        }
    }

    #[test]
    fn edits_from_the_bus_are_checked() {
        use crate::project::{Clip, ClipKind, Project};
        let mut p = Project::default();
        let kind = ClipKind::Media {
            path: "/x.mov".into(),
            has_video: true,
            has_audio: true,
            src_w: 1920,
            src_h: 1080,
            src_duration: 20.0,
        };
        let id = crate::edit::add_clip(&mut p, TrackRef::Video, Clip::new(kind, 0.0, 10.0), 0.0);
        let mut go = |j: String| apply(&mut p, &parse(&j).unwrap(), 2.0);
        assert!(go(r#"{"cmd":"play"}"#.into()).is_none());
        let fx = |set: &str| format!(r#"{{"cmd":"fx","id":{id},"set":{set}}}"#);
        go(fx(r#"{"fade_in":1,"spatial":{"vhs":500}}"#))
            .unwrap()
            .unwrap();
        go(fx(r#"{"spatial":{"grain":20}}"#)).unwrap().unwrap();
        for bad in [
            fx(r#"{"sparkle":1}"#),
            fx(r#"{"fade_in":"long"}"#),
            fx(r#"{"speed":2}"#),
            r#"{"cmd":"fx","id":99,"set":{}}"#.to_string(),
            r#"{"cmd":"speed","speed":2}"#.to_string(),
            r#"{"cmd":"title.add","text":"x","at":-4}"#.to_string(),
            r#"{"cmd":"shape","width":100}"#.to_string(),
            r#"{"cmd":"caption.add","start":3,"end":2,"text":"x"}"#.to_string(),
        ] {
            assert!(go(bad.clone()).unwrap().is_err(), "{bad}");
        }
        go(r#"{"cmd":"speed","a":2,"b":4,"speed":0.5}"#.into())
            .unwrap()
            .unwrap();
        go(r#"{"cmd":"title.add","text":"Hi","over":true}"#.into())
            .unwrap()
            .unwrap();
        go(r#"{"cmd":"shape","width":2160,"height":3840}"#.into())
            .unwrap()
            .unwrap();
        let f = &p.video.clips[0].fx;
        assert_eq!(
            (f.fade_in, f.spatial.vhs, f.spatial.grain),
            (1.0, 100.0, 20.0)
        );
        assert!((p.video.end() - 12.0).abs() < 1e-6);
        assert_eq!(p.overlay[0].clips[0].start, 2.0);
        assert!(p.is_vertical());
    }

    #[test]
    fn scope_defaults_to_all() {
        assert_eq!(
            parse(r#"{"cmd":"delete","a":1,"b":2}"#).unwrap(),
            Command::Delete {
                a: 1.0,
                b: 2.0,
                scope: Scope::All
            }
        );
    }

    #[test]
    fn bad_json_is_a_friendly_error() {
        assert!(parse("make it pretty")
            .unwrap_err()
            .contains("not a Phosphor Film command"));
    }

    #[test]
    fn socket_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_RUNTIME_DIR", dir.path());
        let (_server, rx) = serve().unwrap();
        let mode = std::fs::metadata(socket_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        std::thread::spawn(move || {
            let req = rx.recv().unwrap();
            assert_eq!(req.command, Command::Ping);
            req.reply
                .send(Reply::ok(serde_json::json!("pong")))
                .unwrap();
        });
        let r = send(r#"{"cmd":"ping"}"#).unwrap();
        assert!(r.ok);
        assert_eq!(r.data, serde_json::json!("pong"));
    }
}
