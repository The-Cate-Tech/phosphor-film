// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Export presets and the arithmetic behind them.
//!
//! Two goals the user asked for (docs/EXPORT.md explains every number):
//!
//! * **Blu-ray** — a file sized to fit a 25/50/100 GB disc. Two kinds:
//!   - *Blu-ray player ready*: 1920x1080 H.264 High@4.1, video at most
//!     40 Mbit/s, AC-3 audio, in an `.m2ts` stream. This is what a Blu-ray
//!     player can play once the disc is authored (authoring a playable disc
//!     menu is on the roadmap with Phosphor Burn).
//!   - *Archive (fill the disc)*: full resolution, HEVC 10-bit in `.mkv`,
//!     bitrate chosen so the file just fits the disc (as a data disc).
//! * **Jellyfin / streaming** — HEVC 10-bit at constant quality (or H.264 for
//!   older TVs), AAC audio, `.mkv`. Smaller, still high fidelity.
//!
//! Encoders are picked from what is installed, GPU first (NVENC), then the
//! free software encoders. Nothing here downloads anything.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Disc {
    Bd25,
    Bd50,
    Bd100,
}

impl Disc {
    /// Usable bytes. Nominal capacity (decimal GB) less 4% for the file
    /// system, error-correction spares and a safety margin.
    pub fn usable_bytes(self) -> f64 {
        let nominal = match self {
            Disc::Bd25 => 25.0e9,
            Disc::Bd50 => 50.0e9,
            Disc::Bd100 => 100.0e9,
        };
        nominal * 0.96
    }

    pub fn label(self) -> &'static str {
        match self {
            Disc::Bd25 => "BD-25 (25 GB)",
            Disc::Bd50 => "BD-50 (50 GB, M-DISC DL)",
            Disc::Bd100 => "BD-XL (100 GB)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "preset")]
pub enum Preset {
    BluRayPlayer {
        disc: Disc,
    },
    BluRayArchive {
        disc: Disc,
    },
    Jellyfin {
        hevc: bool,
    },
    /// MP4 for YouTube, X, phones and nearly everything else.
    Web,
    /// AVI for older software.
    Avi,
    /// A short silent loop.
    Gif,
    /// Just the sound.
    Sound {
        format: SoundFormat,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundFormat {
    Wav,
    Flac,
    Mp3,
    M4a,
    Opus,
}

/// Everything the Silver Screen Export window can ask for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Options {
    pub preset: Preset,
    /// None = the film's own size.
    #[serde(default)]
    pub size: Option<Size>,
    /// None = the film's own frame rate.
    #[serde(default)]
    pub fps: Option<(i32, i32)>,
    #[serde(default)]
    pub keep_pixels: bool,
    /// Also write the captions next to the film as a .srt file.
    #[serde(default)]
    pub srt: bool,
}

impl Options {
    pub fn new(preset: Preset) -> Options {
        Options {
            preset,
            size: match preset {
                Preset::Web | Preset::Avi => Some(Size::P1080),
                _ => None,
            },
            fps: None,
            keep_pixels: false,
            srt: false,
        }
    }
}

/// Output sizes by their everyday names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Size {
    #[serde(rename = "480p")]
    P480,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "1440p")]
    P1440,
    #[serde(rename = "4k")]
    K4,
    #[serde(rename = "6k")]
    K6,
}

impl Size {
    pub const ALL: [Size; 6] = [
        Size::P480,
        Size::P720,
        Size::P1080,
        Size::P1440,
        Size::K4,
        Size::K6,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Size::P480 => "480p",
            Size::P720 => "720p",
            Size::P1080 => "1080p (Full HD)",
            Size::P1440 => "1440p",
            Size::K4 => "4K",
            Size::K6 => "6K",
        }
    }
    /// Short name for files and the terminal.
    pub fn id(self) -> &'static str {
        match self {
            Size::P480 => "480p",
            Size::P720 => "720p",
            Size::P1080 => "1080p",
            Size::P1440 => "1440p",
            Size::K4 => "4k",
            Size::K6 => "6k",
        }
    }
    pub fn from_id(s: &str) -> Option<Size> {
        Size::ALL
            .into_iter()
            .find(|x| x.id().eq_ignore_ascii_case(s))
    }
    fn short(self) -> f64 {
        match self {
            Size::P480 => 480.0,
            Size::P720 => 720.0,
            Size::P1080 => 1080.0,
            Size::P1440 => 1440.0,
            Size::K4 => 2160.0,
            Size::K6 => 3456.0,
        }
    }
    /// This size in the film's own shape, the way YouTube counts it: wide
    /// films fill the width (2.39:1 at 1080p is 1920x804), squarer ones fill
    /// the height, and vertical ones are turned round (1080x1920).
    pub fn frame(self, canvas_w: u32, canvas_h: u32) -> (u32, u32) {
        let a = canvas_w.max(1) as f64 / canvas_h.max(1) as f64;
        let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
        let box_long = self.short() * 16.0 / 9.0;
        let fit = |a: f64| {
            if a >= 16.0 / 9.0 {
                (even(box_long), even(box_long / a))
            } else {
                (even(self.short() * a), even(self.short()))
            }
        };
        if a >= 1.0 {
            fit(a)
        } else {
            let (l, s) = fit(1.0 / a);
            (s, l)
        }
    }
}

/// Frame rates people ask for by name. The first choice in the window is
/// always "same as the footage".
pub const FRAME_RATES: &[(&str, (i32, i32))] = &[
    ("23.976 (cinema on TV)", (24000, 1001)),
    ("24 (cinema)", (24, 1)),
    ("25 (PAL)", (25, 1)),
    ("29.97 (US TV)", (30000, 1001)),
    ("30", (30, 1)),
    ("50", (50, 1)),
    ("59.94", (60000, 1001)),
    ("60 (smooth)", (60, 1)),
];

/// GIFs: 12.5 pictures a second (GIF counts time in hundredths).
pub const GIF_FPS: (i32, i32) = (25, 2);
pub const GIF_MAX_WIDTH: u32 = 480;
pub const GIF_MAX_SECONDS: f64 = 20.0;

impl Preset {
    pub fn label(&self) -> String {
        match self {
            Preset::BluRayPlayer { disc } => format!("Blu-ray player ready, {}", disc.label()),
            Preset::BluRayArchive { disc } => format!("Blu-ray archive, fill {}", disc.label()),
            Preset::Jellyfin { hevc: true } => "Jellyfin / streaming (HEVC 10-bit)".into(),
            Preset::Jellyfin { hevc: false } => "Jellyfin / streaming (H.264, older TVs)".into(),
            Preset::Web => "YouTube, X and most things (MP4)".into(),
            Preset::Avi => "AVI for older software".into(),
            Preset::Gif => "Short GIF".into(),
            Preset::Sound { format } => format!(
                "Sound only ({})",
                match format {
                    SoundFormat::Wav => "WAV",
                    SoundFormat::Flac => "FLAC",
                    SoundFormat::Mp3 => "MP3",
                    SoundFormat::M4a => "M4A",
                    SoundFormat::Opus => "Opus",
                }
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    H264,
    Hevc10,
    /// No video codec: sound-only files and GIFs.
    None,
}

/// What the export will use. Built by `plan`, turned into a GStreamer
/// encoding profile by `timeline::render`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Plan {
    pub codec: Codec,
    pub video_factory: String,
    pub video_caps: String,
    /// kbit/s; None = constant quality.
    pub video_kbps: Option<u32>,
    pub constant_quality: Option<u32>,
    pub width: u32,
    pub height: u32,
    pub audio_factory: String,
    pub audio_caps: String,
    pub audio_kbps: u32,
    pub container_caps: String,
    pub extension: &'static str,
    pub estimated_bytes: Option<f64>,
    pub uses_gpu: bool,
    pub notes: Vec<String>,
    /// Some(f): frames are stored squeezed (width / f) with a pixel aspect
    /// ratio of f, and players stretch them on playback.
    pub pixel_aspect: Option<f64>,
    /// Some = a different frame rate from the film's.
    pub fps: Option<(i32, i32)>,
}

impl Plan {
    pub fn is_gif(&self) -> bool {
        self.extension == "gif"
    }
    pub fn is_sound_only(&self) -> bool {
        self.codec == Codec::None && !self.is_gif()
    }
}

pub const MP3_FACTORIES: &[&str] = &["lamemp3enc", "avenc_mp3"];
pub const H264_FACTORIES: &[&str] = &[
    "nvh264enc",
    "nvcudah264enc",
    "x264enc",
    "vah264enc",
    "openh264enc",
];
pub const HEVC_FACTORIES: &[&str] = &["nvh265enc", "nvcudah265enc", "x265enc", "vah265enc"];
pub const AC3_FACTORIES: &[&str] = &["avenc_ac3"];
pub const AAC_FACTORIES: &[&str] = &["fdkaacenc", "voaacenc", "avenc_aac"];
pub const OPUS_FACTORIES: &[&str] = &["opusenc"];

fn pick(available: &[String], wanted: &[&str]) -> Option<String> {
    wanted
        .iter()
        .find(|w| available.iter().any(|a| a == *w))
        .map(|s| s.to_string())
}

pub fn is_gpu_encoder(f: &str) -> bool {
    f.starts_with("nv") || f.starts_with("va")
}

/// Blu-ray video cap (player ready): 40 Mbit/s video.
pub const BD_MAX_VIDEO_KBPS: u32 = 40_000;
/// Archive ceiling: past this, bigger files stop looking better.
pub const ARCHIVE_MAX_KBPS: u32 = 150_000;
pub const ARCHIVE_MIN_KBPS: u32 = 4_000;

/// Video bitrate that fills `bytes` over `seconds`, after audio and 1.5%
/// container overhead.
pub fn fill_kbps(bytes: f64, seconds: f64, audio_kbps: u32) -> f64 {
    let total_kbps = bytes * 8.0 / seconds.max(1.0) / 1000.0;
    total_kbps * 0.985 - audio_kbps as f64
}

pub fn plan(
    preset: Preset,
    duration_s: f64,
    canvas_w: u32,
    canvas_h: u32,
    available: &[String],
) -> Result<Plan, String> {
    let mut notes = Vec::new();
    match preset {
        Preset::BluRayPlayer { disc } => {
            let vf = pick(available, &H264_FACTORIES[..4])
                .ok_or("no H.264 encoder that can make Blu-ray video is installed (see Codecs)")?;
            let af = pick(available, AC3_FACTORIES)
                .ok_or("no AC-3 audio encoder is installed (gst-libav, see Codecs)")?;
            let audio = 640;
            let fill = fill_kbps(disc.usable_bytes(), duration_s, audio);
            let kbps = fill.min(BD_MAX_VIDEO_KBPS as f64);
            if kbps < 8_000.0 {
                return Err(format!(
                    "{:.0} minutes is too long for {} at Blu-ray quality; pick a bigger disc",
                    duration_s / 60.0,
                    disc.label()
                ));
            }
            if fill > BD_MAX_VIDEO_KBPS as f64 {
                notes.push(
                    "Capped at the Blu-ray maximum of 40 Mbit/s; the disc will have room left."
                        .into(),
                );
            }
            // Blu-ray is 1920x1080; wider pictures get black bars top and bottom.
            let (w, h) = (1920, 1080);
            if (canvas_w as f64 / canvas_h as f64 - 16.0 / 9.0).abs() > 0.01 {
                notes.push("Your picture isn't 16:9, so it is letterboxed inside 1920x1080 as Blu-ray requires.".into());
            }
            let kbps = kbps.round() as u32;
            Ok(Plan {
                codec: Codec::H264,
                uses_gpu: is_gpu_encoder(&vf),
                video_factory: vf,
                video_caps: "video/x-h264,profile=high,level=(string)4.1,stream-format=byte-stream"
                    .into(),
                video_kbps: Some(kbps),
                constant_quality: None,
                width: w,
                height: h,
                audio_factory: af,
                audio_caps: "audio/x-ac3".into(),
                audio_kbps: audio,
                container_caps: "video/mpegts,systemstream=true,packetsize=192".into(),
                extension: "m2ts",
                estimated_bytes: Some((kbps + audio) as f64 * 1000.0 / 8.0 * duration_s * 1.015),
                notes,
                pixel_aspect: None,
                fps: None,
            })
        }
        Preset::BluRayArchive { disc } => {
            let (vf, codec) = match pick(available, HEVC_FACTORIES) {
                Some(f) => (f, Codec::Hevc10),
                None => {
                    notes.push(
                        "No HEVC encoder found; using H.264 (bigger files for the same look)."
                            .into(),
                    );
                    (
                        pick(available, H264_FACTORIES)
                            .ok_or("no video encoder is installed (see Codecs)")?,
                        Codec::H264,
                    )
                }
            };
            let (af, acaps, audio) = audio_pick(available)?;
            let fill = fill_kbps(disc.usable_bytes(), duration_s, audio);
            if fill < ARCHIVE_MIN_KBPS as f64 {
                return Err(format!(
                    "{:.0} minutes won't fit {} at a watchable quality",
                    duration_s / 60.0,
                    disc.label()
                ));
            }
            let kbps = fill.min(ARCHIVE_MAX_KBPS as f64).round() as u32;
            if fill > ARCHIVE_MAX_KBPS as f64 {
                notes.push(format!(
                    "Capped at {} Mbit/s; more wouldn't look better, so the disc will have room left.",
                    ARCHIVE_MAX_KBPS / 1000
                ));
            }
            let (w, h) = limit_for(codec, canvas_w, canvas_h, &mut notes);
            Ok(Plan {
                video_caps: video_caps(codec),
                uses_gpu: is_gpu_encoder(&vf),
                video_factory: vf,
                codec,
                video_kbps: Some(kbps),
                constant_quality: None,
                width: w,
                height: h,
                audio_factory: af,
                audio_caps: acaps,
                audio_kbps: audio,
                container_caps: "video/x-matroska".into(),
                extension: "mkv",
                estimated_bytes: Some((kbps + audio) as f64 * 1000.0 / 8.0 * duration_s * 1.015),
                notes,
                pixel_aspect: None,
                fps: None,
            })
        }
        Preset::Jellyfin { hevc } => {
            let (vf, codec) = if hevc {
                match pick(available, HEVC_FACTORIES) {
                    Some(f) => (f, Codec::Hevc10),
                    None => {
                        notes.push("No HEVC encoder found; using H.264.".into());
                        (
                            pick(available, H264_FACTORIES)
                                .ok_or("no video encoder is installed")?,
                            Codec::H264,
                        )
                    }
                }
            } else {
                (
                    pick(available, H264_FACTORIES).ok_or("no H.264 encoder is installed")?,
                    Codec::H264,
                )
            };
            let (af, acaps, audio) = audio_pick(available)?;
            let (w, h) = limit_for(codec, canvas_w, canvas_h, &mut notes);
            Ok(Plan {
                video_caps: video_caps(codec),
                uses_gpu: is_gpu_encoder(&vf),
                video_factory: vf,
                codec,
                video_kbps: None,
                // NVENC CQ / x264-x265 CRF. 22 HEVC / 20 H.264 looks clean
                // on a TV while staying small.
                constant_quality: Some(if codec == Codec::Hevc10 { 22 } else { 20 }),
                width: w,
                height: h,
                audio_factory: af,
                audio_caps: acaps,
                audio_kbps: audio,
                container_caps: "video/x-matroska".into(),
                extension: "mkv",
                estimated_bytes: None,
                notes,
                pixel_aspect: None,
                fps: None,
            })
        }
        Preset::Web | Preset::Avi => {
            let vf = pick(available, H264_FACTORIES)
                .ok_or("no H.264 encoder is installed (see Codecs)")?;
            let avi = preset == Preset::Avi;
            let (af, acaps, audio) = if avi {
                match pick(available, MP3_FACTORIES) {
                    Some(f) => (f, "audio/mpeg,mpegversion=1,layer=3".into(), 256),
                    None => (String::new(), "audio/x-raw,format=S16LE".into(), 1536),
                }
            } else {
                let f = pick(available, AAC_FACTORIES)
                    .ok_or("MP4 needs an AAC sound encoder and none is installed (see Codecs)")?;
                (f, "audio/mpeg,mpegversion=4".into(), 256)
            };
            let (w, h) = limit_for(Codec::H264, canvas_w, canvas_h, &mut notes);
            Ok(Plan {
                // 4:2:0 is what every phone, browser and TV can play.
                video_caps: if avi {
                    "video/x-h264,profile=high,stream-format=byte-stream".into()
                } else {
                    video_caps(Codec::H264)
                },
                uses_gpu: is_gpu_encoder(&vf),
                video_factory: vf,
                codec: Codec::H264,
                video_kbps: None,
                constant_quality: Some(19),
                width: w,
                height: h,
                audio_factory: af,
                audio_caps: acaps,
                audio_kbps: audio,
                container_caps: if avi {
                    "video/x-msvideo".into()
                } else {
                    "video/quicktime,variant=iso".into()
                },
                extension: if avi { "avi" } else { "mp4" },
                estimated_bytes: None,
                notes,
                pixel_aspect: None,
                fps: None,
            })
        }
        Preset::Gif => {
            if duration_s > GIF_MAX_SECONDS {
                return Err(format!(
                    "GIFs get huge: highlight {GIF_MAX_SECONDS:.0} seconds or less on the timeline and export just that"
                ));
            }
            let (w, h) =
                crate::desqueeze::fit_within(canvas_w, canvas_h, GIF_MAX_WIDTH, GIF_MAX_WIDTH);
            notes.push("GIFs have no sound and only 256 colours a frame.".into());
            Ok(bare_plan("gif", w, h, notes, Some(GIF_FPS)))
        }
        Preset::Sound { format } => {
            let mut p = bare_plan("wav", canvas_w, canvas_h, notes, None);
            let need = |list: &[&str], what: &str| {
                pick(available, list).ok_or(format!("no {what} encoder is installed (see Codecs)"))
            };
            match format {
                SoundFormat::Wav => {
                    p.audio_caps = "audio/x-raw,format=S24LE".into();
                    p.container_caps = "audio/x-wav".into();
                    p.audio_kbps = 2304;
                }
                SoundFormat::Flac => {
                    p.audio_factory = need(&["flacenc"], "FLAC")?;
                    p.audio_caps = "audio/x-flac".into();
                    p.extension = "flac";
                }
                SoundFormat::Mp3 => {
                    p.audio_factory = need(MP3_FACTORIES, "MP3")?;
                    p.audio_caps = "audio/mpeg,mpegversion=1,layer=3".into();
                    p.audio_kbps = 320;
                    p.extension = "mp3";
                }
                SoundFormat::M4a => {
                    p.audio_factory = need(AAC_FACTORIES, "AAC")?;
                    p.audio_caps = "audio/mpeg,mpegversion=4".into();
                    p.container_caps = "video/quicktime,variant=iso".into();
                    p.audio_kbps = 256;
                    p.extension = "m4a";
                }
                SoundFormat::Opus => {
                    p.audio_factory = need(OPUS_FACTORIES, "Opus")?;
                    p.audio_caps = "audio/x-opus".into();
                    p.container_caps = "application/ogg".into();
                    p.audio_kbps = 192;
                    p.extension = "opus";
                }
            }
            Ok(p)
        }
    }
}

fn bare_plan(
    ext: &'static str,
    w: u32,
    h: u32,
    notes: Vec<String>,
    fps: Option<(i32, i32)>,
) -> Plan {
    Plan {
        codec: Codec::None,
        video_factory: String::new(),
        video_caps: String::new(),
        video_kbps: None,
        constant_quality: None,
        width: w,
        height: h,
        audio_factory: String::new(),
        audio_caps: String::new(),
        audio_kbps: 0,
        container_caps: String::new(),
        extension: ext,
        estimated_bytes: None,
        uses_gpu: false,
        notes,
        pixel_aspect: None,
        fps,
    }
}

/// `plan` plus the size, frame rate and keep-pixels choices. The window,
/// the terminal and the command bus all come through here.
pub fn plan_with(
    o: &Options,
    p: &crate::project::Project,
    available: &[String],
) -> Result<Plan, String> {
    let (cw, ch) = (p.canvas.width, p.canvas.height);
    let fixed = matches!(
        o.preset,
        Preset::BluRayPlayer { .. } | Preset::Gif | Preset::Sound { .. }
    );
    let (w, h) = match o.size {
        Some(s) if !fixed => s.frame(cw, ch),
        _ => (cw, ch),
    };
    let mut plan = plan(o.preset, p.duration(), w, h, available)?;
    if (w > cw || h > ch) && !fixed {
        plan.notes.push(format!(
            "Your film is {cw}x{ch}; making it bigger won't add detail."
        ));
    }
    if o.keep_pixels {
        let f = crate::anamorphic::uniform_squeeze(p)
            .ok_or("keep recorded pixels needs every video clip to share one anamorphic squeeze")?;
        if matches!(plan.extension, "avi" | "gif") || plan.is_sound_only() {
            return Err("this kind of file can't carry the anamorphic flag".into());
        }
        plan = keep_recorded_pixels(plan, w, h, f)?;
    }
    if let (Some((n, d)), false) = (
        o.fps,
        matches!(o.preset, Preset::Gif | Preset::Sound { .. }),
    ) {
        if n <= 0 || d <= 0 || !(1.0..=240.0).contains(&(n as f64 / d as f64)) {
            return Err("that isn't a frame rate Film can make".into());
        }
        if matches!(o.preset, Preset::BluRayPlayer { .. })
            && ![(24000, 1001), (24, 1)].contains(&(n, d))
        {
            return Err("Blu-ray players only take 1080p at 23.976 or 24".into());
        }
        if (n as f64 / d as f64 - p.canvas.fps()).abs() > 0.001 {
            plan.fps = Some((n, d));
        }
    }
    Ok(plan)
}

/// Every file the film is made from. An export must never land on one.
pub fn sources(p: &crate::project::Project) -> Vec<std::path::PathBuf> {
    use crate::project::{ClipKind, Project};
    Project::all_tracks()
        .into_iter()
        .flat_map(|t| p.track(t).clips.iter())
        .flat_map(|c| {
            let own = match &c.kind {
                ClipKind::Media { path, .. } | ClipKind::Image { path, .. } => Some(path.into()),
                _ => None,
            };
            let behind = match c.fx.background.as_ref().map(|b| &b.what) {
                Some(
                    crate::fx::Behind::Picture { path, .. }
                    | crate::fx::Behind::Video { path, .. },
                ) => Some(path.into()),
                _ => None,
            };
            own.into_iter().chain(behind)
        })
        .collect()
}

pub fn check_target(p: &crate::project::Project, out: &std::path::Path) -> Result<(), String> {
    let real = |x: &std::path::Path| std::fs::canonicalize(x).unwrap_or(x.to_path_buf());
    if sources(p).iter().any(|s| real(s) == real(out)) {
        return Err(format!(
            "{} is one of the clips in this film. Pick another name so your footage isn't overwritten.",
            out.display()
        ));
    }
    match out.parent() {
        Some(d) if d.as_os_str().is_empty() || d.is_dir() => Ok(()),
        _ => Err("that folder doesn't exist".into()),
    }
}

/// Where an export is written until it's finished: a failed or cancelled
/// one never leaves a broken file under the real name.
pub fn part_path(out: &std::path::Path) -> std::path::PathBuf {
    let mut n = std::ffi::OsString::from(".");
    n.push(out.file_name().unwrap_or_default());
    n.push(".part");
    out.with_file_name(n)
}

/// "Keep recorded pixels": store an anamorphic film at its squeezed width
/// with a pixel-aspect flag instead of resizing it. No resampling, smaller
/// files, and the encoder's width limit applies to the squeezed width.
/// Jellyfin, mpv and VLC honour the flag. Not for Blu-ray player discs,
/// which must be 1920x1080 square-pixel.
pub fn keep_recorded_pixels(
    mut plan: Plan,
    canvas_w: u32,
    canvas_h: u32,
    factor: f64,
) -> Result<Plan, String> {
    if plan.extension == "m2ts" {
        return Err(
            "Blu-ray player discs must be 1920x1080; keep-pixels is for archive and Jellyfin files"
                .into(),
        );
    }
    if factor <= 1.0 {
        return Err("only for anamorphic footage".into());
    }
    // Nearest even width (encoders need even sizes): 5106 / 1.33 -> 3840.
    let stored_w = ((canvas_w as f64 / factor / 2.0).round() * 2.0) as u32;
    let mut notes: Vec<String> = plan
        .notes
        .into_iter()
        .filter(|n| !n.starts_with("Scaled from"))
        .collect();
    let (w, h) = limit_for(plan.codec, stored_w.max(2), canvas_h, &mut notes);
    notes.push(format!(
        "Stored at {w}x{h} with a {factor:.2}x pixel-aspect flag: players show it {}x{h}.",
        (w as f64 * factor).round() as u32
    ));
    plan.width = w;
    plan.height = h;
    plan.notes = notes;
    plan.pixel_aspect = Some(factor);
    Ok(plan)
}

fn video_caps(c: Codec) -> String {
    match c {
        Codec::H264 => "video/x-h264,profile=high".into(),
        Codec::Hevc10 => "video/x-h265,profile=main-10".into(),
        Codec::None => String::new(),
    }
}

fn audio_pick(available: &[String]) -> Result<(String, String, u32), String> {
    if let Some(f) = pick(available, AAC_FACTORIES) {
        return Ok((f, "audio/mpeg,mpegversion=4".into(), 256));
    }
    if let Some(f) = pick(available, OPUS_FACTORIES) {
        return Ok((f, "audio/x-opus".into(), 192));
    }
    Err("no AAC or Opus audio encoder is installed (see Codecs)".into())
}

fn limit_for(codec: Codec, w: u32, h: u32, notes: &mut Vec<String>) -> (u32, u32) {
    let (mw, mh) = match codec {
        // Vertical films get the same limit turned round.
        Codec::H264 if h > w => (2304, 4096),
        Codec::H264 | Codec::None => (4096, 2304),
        Codec::Hevc10 => (8192, 4320),
    };
    let r = crate::desqueeze::fit_within(w, h, mw, mh);
    if r != (w, h) {
        notes.push(format!(
            "Scaled from {w}x{h} to {}x{} to stay within the encoder's limit.",
            r.0, r.1
        ));
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn avail(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn fill_math() {
        // 2 hours on a BD-25: ~27 Mbit/s of video after 640k audio.
        let k = fill_kbps(Disc::Bd25.usable_bytes(), 7200.0, 640);
        assert!((k - 25_633.0).abs() < 50.0, "{k}");
    }

    #[test]
    fn bluray_player_prefers_nvenc_and_caps_bitrate() {
        let p = plan(
            Preset::BluRayPlayer { disc: Disc::Bd50 },
            600.0,
            3840,
            2160,
            &avail(&["x264enc", "nvh264enc", "avenc_ac3"]),
        )
        .unwrap();
        assert_eq!(p.video_factory, "nvh264enc");
        assert_eq!(p.video_kbps, Some(BD_MAX_VIDEO_KBPS));
        assert_eq!((p.width, p.height), (1920, 1080));
        assert_eq!(p.extension, "m2ts");
        assert!(p.uses_gpu);
    }

    #[test]
    fn bluray_too_long_is_refused() {
        let e = plan(
            Preset::BluRayPlayer { disc: Disc::Bd25 },
            7.0 * 3600.0,
            1920,
            1080,
            &avail(&["x264enc", "avenc_ac3"]),
        );
        assert!(e.is_err());
    }

    #[test]
    fn archive_fills_disc_with_hevc() {
        let p = plan(
            Preset::BluRayArchive { disc: Disc::Bd25 },
            3600.0,
            5108,
            2160,
            &avail(&["x265enc", "avenc_aac"]),
        )
        .unwrap();
        assert_eq!(p.codec, Codec::Hevc10);
        let est = p.estimated_bytes.unwrap();
        assert!(est < Disc::Bd25.usable_bytes() && est > Disc::Bd25.usable_bytes() * 0.97);
        assert_eq!((p.width, p.height), (5108, 2160));
    }

    #[test]
    fn jellyfin_constant_quality() {
        let p = plan(
            Preset::Jellyfin { hevc: true },
            600.0,
            11904,
            3968,
            &avail(&["nvh265enc", "opusenc"]),
        )
        .unwrap();
        assert_eq!(p.constant_quality, Some(22));
        assert_eq!(p.audio_factory, "opusenc");
        assert!(p.width <= 8192);
    }

    #[test]
    fn keep_pixels_stores_squeezed_width() {
        let p = plan(
            Preset::Jellyfin { hevc: false },
            60.0,
            5106,
            2160,
            &avail(&["x264enc", "opusenc"]),
        )
        .unwrap();
        assert_eq!(p.width, 4096);
        let k = keep_recorded_pixels(p, 5106, 2160, 1.33).unwrap();
        assert_eq!((k.width, k.height), (3840, 2160));
        assert_eq!(k.pixel_aspect, Some(1.33));
        let b = plan(
            Preset::BluRayPlayer { disc: Disc::Bd50 },
            60.0,
            5106,
            2160,
            &avail(&["x264enc", "avenc_ac3"]),
        )
        .unwrap();
        assert!(keep_recorded_pixels(b, 5106, 2160, 1.33).is_err());
    }

    #[test]
    fn sizes_follow_the_shape() {
        assert_eq!(Size::P1080.frame(3840, 2160), (1920, 1080));
        assert_eq!(Size::P1080.frame(5742, 2404), (1920, 804));
        assert_eq!(Size::P1080.frame(1080, 1920), (1080, 1920));
        assert_eq!(Size::P720.frame(2880, 2160), (960, 720));
        assert_eq!(Size::P480.frame(3840, 2160), (854, 480));
        assert_eq!(Size::K6.frame(3840, 2160), (6144, 3456));
        assert_eq!(Size::P1080.frame(1000, 1000), (1080, 1080));
        for s in Size::ALL {
            assert_eq!(Size::from_id(s.id()), Some(s));
            let j = serde_json::to_string(&s).unwrap();
            assert_eq!(j.trim_matches('"'), s.id());
        }
    }

    #[test]
    fn options_choose_size_and_rate() {
        let av = avail(&["x264enc", "avenc_aac", "avenc_ac3"]);
        let p = crate::project::Project::default();
        let o = Options::new(Preset::Web);
        let pl = plan_with(&o, &p, &av).unwrap();
        assert_eq!((pl.width, pl.height, pl.extension), (1920, 1080, "mp4"));
        assert_eq!(pl.fps, None);
        let o2 = Options {
            fps: Some((60, 1)),
            size: Some(Size::K4),
            ..o.clone()
        };
        let pl = plan_with(&o2, &p, &av).unwrap();
        assert_eq!((pl.width, pl.fps), (3840, Some((60, 1))));
        assert!(plan_with(
            &Options {
                fps: Some((0, 1)),
                ..o.clone()
            },
            &p,
            &av
        )
        .is_err());
        let br = Options {
            fps: Some((60, 1)),
            ..Options::new(Preset::BluRayPlayer { disc: Disc::Bd50 })
        };
        assert!(plan_with(&br, &p, &av).is_err());
        // AVI without an MP3 encoder still has sound.
        let a = plan_with(&Options::new(Preset::Avi), &p, &av).unwrap();
        assert!(a.audio_caps.starts_with("audio/x-raw"));
    }

    #[test]
    fn never_exports_over_the_footage() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.mov");
        std::fs::write(&f, b"x").unwrap();
        let mut p = crate::project::Project::default();
        p.video.clips.push(crate::project::Clip::new(
            crate::project::ClipKind::Image {
                path: f.display().to_string(),
                src_w: 2,
                src_h: 2,
            },
            0.0,
            1.0,
        ));
        assert!(check_target(&p, &d.path().join("./a.mov")).is_err());
        assert!(check_target(&p, &d.path().join("b.mov")).is_ok());
        assert!(check_target(&p, &d.path().join("nope/b.mov")).is_err());
    }

    #[test]
    fn missing_encoders_explain_themselves() {
        let e = plan(
            Preset::Jellyfin { hevc: false },
            60.0,
            1920,
            1080,
            &avail(&["opusenc"]),
        )
        .unwrap_err();
        assert!(e.contains("H.264"));
    }
}
