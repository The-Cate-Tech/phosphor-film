// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Looking inside a file before it goes on the timeline: what it is, how
//! long, how big, and whether this machine can decode it (with a plain
//! explanation when it can't, or can only on the CPU).

use gst_pbutils::prelude::*;
use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub caps: String,
    pub depth: u32,
    pub chroma: String,
    /// Display name, e.g. "H.264 4:2:2 10-bit".
    pub format: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct MediaInfo {
    pub uri: String,
    pub duration: f64,
    pub video: Option<VideoInfo>,
    pub audio_streams: usize,
    pub audio_channels: u32,
    pub audio_caps: String,
    pub is_image: bool,
    pub notes: Vec<String>,
    /// Lens Film wrote into the file (captures), if any.
    #[serde(skip)]
    pub lens_tag: Option<crate::desqueeze::Desqueeze>,
    /// Pixel aspect ratio the file declares (1.0 = square pixels).
    pub pixel_aspect: f64,
    /// Filmed sideways, with a note in the file to turn it upright.
    pub turned: bool,
}

pub const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "tif", "tiff", "bmp", "gif"];

pub fn is_image_path(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
        || crate::stills::is_raw(p)
}

pub fn to_uri(path: &std::path::Path) -> String {
    // A RAW photo stands for the finished picture inside it.
    let inner = crate::stills::is_raw(path)
        .then(|| crate::stills::picture_of(path).ok())
        .flatten();
    let path = inner.as_deref().unwrap_or(path);
    let path = &std::path::absolute(path).unwrap_or(path.to_path_buf());
    gst::glib::filename_to_uri(path, None)
        .map(|u| u.to_string())
        .unwrap_or_else(|_| format!("file://{}", path.display()))
}

/// Describe caps like the camera manual does.
pub fn describe_video_caps(caps: &str) -> (String, u32, String) {
    let codec = if caps.starts_with("video/x-h264") {
        "H.264"
    } else if caps.starts_with("video/x-h265") {
        "H.265/HEVC"
    } else if caps.starts_with("video/x-prores") {
        "Apple ProRes"
    } else if caps.starts_with("video/x-raw") {
        "Uncompressed"
    } else {
        "Video"
    };
    let field = |k: &str| -> Option<String> {
        let i = caps.find(&format!("{k}=(string)"))?;
        let rest = &caps[i + k.len() + 9..];
        Some(rest.split([',', ';']).next()?.trim_matches('"').to_string())
    };
    let profile = field("profile").unwrap_or_default();
    let chroma = field("chroma-format").unwrap_or_else(|| {
        if profile.contains("4:2:2") || profile.contains("422") {
            "4:2:2".into()
        } else if profile.is_empty() {
            String::new()
        } else {
            "4:2:0".into()
        }
    });
    let depth = caps
        .find("bit-depth-luma=(uint)")
        .and_then(|i| caps[i + 21..].split([',', ';']).next()?.parse().ok())
        .unwrap_or(if profile.contains("10") || profile.contains("4:2:2") {
            10
        } else {
            8
        });
    let prores = if codec == "Apple ProRes" {
        match field("variant").as_deref() {
            Some("hq") => " 422 HQ",
            Some("standard") => " 422",
            Some("lt") => " 422 LT",
            Some("proxy") => " 422 Proxy",
            Some("4444") => " 4444",
            _ => "",
        }
    } else {
        ""
    };
    let mut name = format!("{codec}{prores}");
    if codec != "Apple ProRes" && !chroma.is_empty() {
        name.push_str(&format!(" {chroma} {depth}-bit"));
    }
    (name, depth, chroma)
}

/// Why a stream will or won't use the GPU, for the info panel.
pub fn decode_notes(v: &VideoInfo, gpu_h264: Option<&str>, gpu_h265: Option<&str>) -> Vec<String> {
    let mut n = Vec::new();
    let h264 = v.caps.starts_with("video/x-h264");
    let h265 = v.caps.starts_with("video/x-h265");
    if h264 && (v.chroma == "4:2:2" || v.depth > 8) {
        n.push(format!(
            "{}: AMD cards, and NVIDIA's before the RTX 50 series, can't decode this, \
             so Film decodes it on the CPU. Film makes a smooth copy to edit with \
             (see under the viewer); until it's ready, scrubbing may stutter.",
            v.format
        ));
    } else if let (true, Some(maker)) = (h264, gpu_h264) {
        n.push(format!("Decoded on the graphics card ({maker})."));
    } else if h265 && v.chroma == "4:2:2" {
        n.push("HEVC 4:2:2: decoded on the CPU (AMD cards, and NVIDIA's before the RTX 50 series, can't).".into());
    } else if let (true, Some(maker)) = (h265, gpu_h265) {
        n.push(format!("Decoded on the graphics card ({maker})."));
    } else if h264 || h265 {
        n.push("Decoded on the CPU (no graphics card decoder found; see Codecs).".into());
    }
    if v.width > 4096 {
        n.push("Wider than 4096: Film previews it scaled down; export keeps full size where the codec allows.".into());
    }
    n
}

pub fn probe(path: &std::path::Path) -> Result<MediaInfo, String> {
    if crate::stills::is_raw(path) {
        crate::stills::picture_of(path)?;
    }
    let uri = to_uri(path);
    let disc = gst_pbutils::Discoverer::new(gst::ClockTime::from_seconds(20))
        .map_err(|e| e.to_string())?;
    let info = disc
        .discover_uri(&uri)
        .map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let mut tag_text = String::new();
    let mut turned = false;
    let mut collect = |tl: &gst::TagList| {
        // Phones record sideways and add "turn me" to the file. GStreamer
        // turns the picture, so the size we go by has to turn too.
        if let Some(o) = tl.get::<gst::tags::ImageOrientation>() {
            turned = matches!(
                o.get(),
                "rotate-90" | "rotate-270" | "flip-rotate-90" | "flip-rotate-270"
            );
        }
        for (name, value) in tl.iter() {
            if name.contains("comment") || name == "description" {
                if let Ok(t) = value.get::<String>() {
                    // Matroska writers may escape '=' ',' '{' with backslashes.
                    let t = t
                        .replace("\\=", "=")
                        .replace("\\,", ",")
                        .replace("\\{", "{")
                        .replace("\\}", "}");
                    tag_text.push_str(&t);
                    tag_text.push('\n');
                }
            }
        }
    };
    // Container tags (deprecated accessor, but the only one that returns
    // the file-level tags Matroska stores our lens in).
    #[allow(deprecated)]
    if let Some(t) = info.tags() {
        collect(&t);
    }
    if let Some(t) = info.stream_info().and_then(|s| s.tags()) {
        collect(&t);
    }
    for st in info.stream_list() {
        if let Some(t) = st.tags() {
            collect(&t);
        }
    }
    let mut m = MediaInfo {
        uri,
        duration: info
            .duration()
            .map(|d| d.nseconds() as f64 / 1e9)
            .unwrap_or(0.0),
        ..Default::default()
    };
    if let Some(vs) = info.video_streams().into_iter().next() {
        let caps = vs.caps().map(|c| c.to_string()).unwrap_or_default();
        let (format, depth, chroma) = describe_video_caps(&caps);
        let fr = vs.framerate();
        let fps = if fr.denom() > 0 {
            fr.numer() as f64 / fr.denom() as f64
        } else {
            0.0
        };
        m.is_image = vs.is_image() || is_image_path(path);
        let par = vs.par();
        m.pixel_aspect = if par.denom() > 0 && par.numer() > 0 {
            par.numer() as f64 / par.denom() as f64
        } else {
            1.0
        };
        let (mut width, mut height) = (vs.width(), vs.height());
        if turned {
            std::mem::swap(&mut width, &mut height);
        }
        m.video = Some(VideoInfo {
            width,
            height,
            fps,
            caps,
            depth,
            chroma,
            format,
        });
    }
    m.turned = turned;
    m.lens_tag = crate::anamorphic::from_tag(&tag_text);
    if m.pixel_aspect == 0.0 {
        m.pixel_aspect = 1.0;
    }
    let audio = info.audio_streams();
    m.audio_streams = audio.len();
    if let Some(a) = audio.first() {
        m.audio_channels = a.channels();
        m.audio_caps = a.caps().map(|c| c.to_string()).unwrap_or_default();
    }
    if let Some(v) = &m.video {
        m.notes = decode_notes(
            v,
            crate::codecs::gpu_decoder("h264"),
            crate::codecs::gpu_decoder("h265"),
        );
    }
    if m.audio_channels >= 4 {
        m.notes.push(format!(
            "{} audio channels (4-channel XLR recording). Film plays them mixed; \
             splitting channels onto separate tracks is on the roadmap.",
            m.audio_channels
        ));
    }
    Ok(m)
}

/// Stop FFmpeg decoders writing straight into the next element's memory.
///
/// gst-libav 1.24 (what Rocky 10 has) aborts the whole program when that
/// memory is laid out for another width, which happens for any picture whose
/// width isn't a multiple of 16: a 1080x1920 Short, for one. The copy this
/// costs is small next to the decoding.
pub fn tame_decoders(pipeline: &impl gst::prelude::IsA<gst::Bin>) {
    use gst::prelude::*;
    pipeline.as_ref().connect_deep_element_added(|_, _, e| {
        let ffmpeg = e.factory().is_some_and(|f| f.name().starts_with("avdec_"));
        if ffmpeg && e.find_property("direct-rendering").is_some() {
            e.set_property("direct-rendering", false);
        }
    });
}

/// One frame of a file as RGB, scaled to fit `max_w` (even width).
pub struct Still {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Still {
    pub fn at(&self, fx: f64, fy: f64) -> [u8; 3] {
        let x = ((self.width - 1) as f64 * fx) as usize;
        let y = ((self.height - 1) as f64 * fy) as usize;
        let o = (y * self.width as usize + x) * 3;
        [self.rgb[o], self.rgb[o + 1], self.rgb[o + 2]]
    }
}

/// Decode the frame at `t` seconds. Used by the green-screen button, the
/// assistant and the tests; never on the GUI thread.
pub fn frame_at(path: &std::path::Path, t: f64, max_w: u32) -> Result<Still, String> {
    use gst::prelude::*;
    let p = gst::parse::launch(
        "uridecodebin name=d ! videoconvert ! videoflip video-direction=auto ! videoscale ! capsfilter name=c ! appsink name=s sync=false max-buffers=1",
    )
    .map_err(|e| e.to_string())?
    .downcast::<gst::Pipeline>()
    .map_err(|_| "not a pipeline".to_string())?;
    tame_decoders(&p);
    p.by_name("d")
        .ok_or("no decoder")?
        .set_property("uri", to_uri(path));
    p.by_name("d").unwrap().set_property(
        "caps",
        gst::Caps::builder("video/x-raw").any_features().build(),
    );
    p.by_name("c").ok_or("no caps")?.set_property(
        "caps",
        gst::Caps::builder("video/x-raw")
            .field("format", "RGB")
            .field("width", gst::IntRange::new(2, max_w.max(2) as i32))
            .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
            .build(),
    );
    let sink = p
        .by_name("s")
        .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
        .ok_or("no sink")?;
    let out = (|| {
        p.set_state(gst::State::Paused)
            .map_err(|_| "can't open that file".to_string())?;
        let (r, _, _) = p.state(gst::ClockTime::from_seconds(15));
        r.map_err(|_| "can't decode that file".to_string())?;
        if t > 0.0 {
            p.seek_simple(
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::ClockTime::from_nseconds((t * 1e9) as u64),
            )
            .map_err(|_| "can't jump to that moment".to_string())?;
        }
        let sample = sink
            .try_pull_preroll(gst::ClockTime::from_seconds(15))
            .ok_or("no picture at that moment")?;
        let caps = sample.caps().ok_or("no caps")?;
        let info = gst_video::VideoInfo::from_caps(caps).map_err(|e| e.to_string())?;
        let buf = sample
            .buffer()
            .ok_or("no buffer")?
            .map_readable()
            .map_err(|e| e.to_string())?;
        let (w, h, stride) = (
            info.width() as usize,
            info.height() as usize,
            info.stride()[0] as usize,
        );
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            rgb.extend_from_slice(&buf[y * stride..y * stride + w * 3]);
        }
        Ok(Still {
            width: w as u32,
            height: h as u32,
            rgb,
        })
    })();
    let _ = p.set_state(gst::State::Null);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s5ii_caps_names() {
        let (n, d, c) = describe_video_caps(
            "video/x-h264, stream-format=(string)avc, profile=(string)high-4:2:2-intra, chroma-format=(string)4:2:2, bit-depth-luma=(uint)10",
        );
        assert_eq!(n, "H.264 4:2:2 10-bit");
        assert_eq!((d, c.as_str()), (10, "4:2:2"));
        let (n, _, _) = describe_video_caps(
            "video/x-h265, profile=(string)main-10, chroma-format=(string)4:2:0, bit-depth-luma=(uint)10",
        );
        assert_eq!(n, "H.265/HEVC 4:2:0 10-bit");
        let (n, _, _) = describe_video_caps("video/x-prores, variant=(string)hq");
        assert_eq!(n, "Apple ProRes 422 HQ");
    }

    #[test]
    fn notes_explain_422_on_cpu() {
        let v = VideoInfo {
            width: 5888,
            height: 3312,
            caps: "video/x-h264".into(),
            depth: 10,
            chroma: "4:2:2".into(),
            format: "H.264 4:2:2 10-bit".into(),
            fps: 29.97,
        };
        let n = decode_notes(&v, Some("NVIDIA"), Some("NVIDIA"));
        assert!(n[0].contains("CPU"));
        assert!(n.iter().any(|s| s.contains("4096")));
    }
}
