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
    BluRayPlayer { disc: Disc },
    BluRayArchive { disc: Disc },
    Jellyfin { hevc: bool },
}

impl Preset {
    pub fn label(&self) -> String {
        match self {
            Preset::BluRayPlayer { disc } => format!("Blu-ray player ready, {}", disc.label()),
            Preset::BluRayArchive { disc } => format!("Blu-ray archive, fill {}", disc.label()),
            Preset::Jellyfin { hevc: true } => "Jellyfin / streaming (HEVC 10-bit)".into(),
            Preset::Jellyfin { hevc: false } => "Jellyfin / streaming (H.264, older TVs)".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    H264,
    Hevc10,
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
}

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
            })
        }
    }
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
        Codec::H264 => (4096, 2304),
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
