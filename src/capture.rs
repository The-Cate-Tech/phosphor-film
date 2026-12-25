// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Record from an HDMI capture card (or any camera/webcam), desqueezed live.
//!
//! Default ("keep the original"): the card's picture is recorded untouched,
//! squeezed as the lens made it, with its sound. The live preview shows it
//! desqueezed (the GTK picture is stretched on the GPU, so it costs
//! nothing), and the lens is written into the file's comment tag. When the
//! file comes onto the timeline Film reads the tag and desqueezes it: one
//! clean resample at export instead of two.
//!
//! "Bake it in": the recorded file is stretched already, for use in other
//! apps. Done on the GPU (CUDA) when NVENC is used, otherwise on the CPU.
//!
//! Files: Matroska (survives a crash or a pulled cable better than MP4),
//! H.265/H.264 video (NVENC first), FLAC sound (lossless, free).
//! docs/CAPTURE.md has the details.

use crate::desqueeze::{fit_within, Desqueeze};
use gst::prelude::*;
use std::path::{Path, PathBuf};

/// One way a device can deliver video.
#[derive(Clone, Debug, PartialEq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub fps_num: i32,
    pub fps_den: i32,
    /// Raw format name (YUY2, NV12…) or "MJPEG".
    pub format: String,
    /// Caps to request from the device.
    pub caps: String,
}

impl Mode {
    pub fn fps(&self) -> f64 {
        self.fps_num as f64 / self.fps_den.max(1) as f64
    }
    pub fn mjpeg(&self) -> bool {
        self.format == "MJPEG"
    }
    pub fn label(&self) -> String {
        format!(
            "{}×{}  {:.2} fps  {}",
            self.width,
            self.height,
            self.fps(),
            self.format
        )
    }
}

/// Modes from a device's caps: raw and MJPEG only, best first, no repeats.
pub fn modes_from_caps(caps: &gst::Caps) -> Vec<Mode> {
    let mut out: Vec<Mode> = Vec::new();
    for s in caps.iter() {
        let name = s.name();
        let format = if name == "image/jpeg" {
            "MJPEG".to_string()
        } else if name == "video/x-raw" {
            match s.get::<&str>("format") {
                Ok(f) => f.to_string(),
                Err(_) => continue,
            }
        } else {
            continue;
        };
        let (Ok(w), Ok(h)) = (s.get::<i32>("width"), s.get::<i32>("height")) else {
            continue;
        };
        let mut rates: Vec<gst::Fraction> = Vec::new();
        if let Ok(f) = s.get::<gst::Fraction>("framerate") {
            rates.push(f);
        } else if let Ok(list) = s.get::<gst::List>("framerate") {
            rates.extend(list.iter().filter_map(|v| v.get::<gst::Fraction>().ok()));
        } else if let Ok(r) = s.get::<gst::FractionRange>("framerate") {
            rates.push(r.max());
        }
        for f in rates {
            if f.numer() <= 0 {
                continue;
            }
            let caps = if format == "MJPEG" {
                format!(
                    "image/jpeg,width={w},height={h},framerate={}/{}",
                    f.numer(),
                    f.denom()
                )
            } else {
                format!(
                    "video/x-raw,format={format},width={w},height={h},framerate={}/{}",
                    f.numer(),
                    f.denom()
                )
            };
            let m = Mode {
                width: w as u32,
                height: h as u32,
                fps_num: f.numer(),
                fps_den: f.denom(),
                format: format.clone(),
                caps,
            };
            if !out.iter().any(|o| {
                o.width == m.width
                    && o.height == m.height
                    && o.fps_num * m.fps_den == m.fps_num * o.fps_den
                    && o.format == m.format
            }) {
                out.push(m);
            }
        }
    }
    // Biggest picture first, then highest frame rate, raw before MJPEG
    // (no decode cost, no compression artefacts).
    out.sort_by(|a, b| {
        (b.width * b.height)
            .cmp(&(a.width * a.height))
            .then(
                b.fps()
                    .partial_cmp(&a.fps())
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(a.mjpeg().cmp(&b.mjpeg()))
    });
    out
}

#[derive(Clone, Debug)]
pub struct Device {
    pub name: String,
    pub device: gst::Device,
    pub modes: Vec<Mode>,
}

/// Capture cards, cameras and microphones GStreamer can see.
pub fn list_devices() -> (Vec<Device>, Vec<Device>) {
    let mon = gst::DeviceMonitor::new();
    let _ = mon.add_filter(Some("Video/Source"), None);
    let _ = mon.add_filter(Some("Audio/Source"), None);
    if mon.start().is_err() {
        return (vec![], vec![]);
    }
    let mut video = Vec::new();
    let mut audio = Vec::new();
    for d in mon.devices() {
        let class = d.device_class();
        let name = d.display_name().to_string();
        if class.contains("Video") {
            let modes = d.caps().map(|c| modes_from_caps(&c)).unwrap_or_default();
            if !modes.is_empty() && !video.iter().any(|v: &Device| v.name == name) {
                video.push(Device {
                    name,
                    device: d,
                    modes,
                });
            }
        } else if class.contains("Audio") {
            audio.push(Device {
                name,
                device: d,
                modes: vec![],
            });
        }
    }
    mon.stop();
    (video, audio)
}

/// Where captures go: ~/Videos/Phosphor Film/Captures.
pub fn default_dir() -> PathBuf {
    dirs::video_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("Phosphor Film")
        .join("Captures")
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub mode: Mode,
    pub desqueeze: Desqueeze,
    /// Record the stretched picture instead of the original.
    pub bake: bool,
    pub out_dir: PathBuf,
}

impl Settings {
    /// Size of the recorded frames.
    pub fn record_size(&self, max_w: u32) -> (u32, u32) {
        if self.bake && self.desqueeze.is_active() {
            let g = self.desqueeze.geometry(self.mode.width, self.mode.height);
            fit_within(g.out_w, g.out_h, max_w, 4320)
        } else {
            (self.mode.width, self.mode.height)
        }
    }

    /// Shape of the live preview (always desqueezed).
    pub fn preview_aspect(&self) -> f64 {
        let g = self.desqueeze.geometry(self.mode.width, self.mode.height);
        g.out_w as f64 / g.out_h.max(1) as f64
    }
}

/// Encoder for live recording: GPU first, and HEVC when the picture is
/// wider than H.264 encoders allow.
pub fn pick_encoder(available: &[String], width: u32) -> Option<(&'static str, &'static str)> {
    let has = |n: &str| available.iter().any(|a| a == n);
    let candidates: &[(&str, &str, u32)] = &[
        ("nvh265enc", "h265parse", 8192),
        ("nvh264enc", "h264parse", 4096),
        ("vah265enc", "h265parse", 7680),
        ("vah264enc", "h264parse", 4096),
        ("x264enc", "h264parse", 4096),
        ("x265enc", "h265parse", 8192),
        ("openh264enc", "h264parse", 4096),
    ];
    candidates
        .iter()
        .find(|(e, p, max)| has(e) && has(p) && width <= *max)
        .map(|(e, p, _)| (*e, *p))
}

fn configure_live_encoder(enc: &gst::Element) {
    let name = enc
        .factory()
        .map(|f| f.name().to_string())
        .unwrap_or_default();
    let set = |k: &str, v: &str| crate::codecs::set_option(enc, k, v);
    match name.as_str() {
        "nvh265enc" | "nvh264enc" => {
            set("preset", "hq");
            set("rc-mode", "vbr");
            set("const-quality", "19");
            set("bitrate", "0");
            set("gop-size", "60");
        }
        "vah265enc" | "vah264enc" => {
            set("rate-control", "cqp");
            for k in ["qpi", "qpp", "qpb"] {
                set(k, "19");
            }
            set("key-int-max", "60");
        }
        "x264enc" => {
            set("speed-preset", "veryfast");
            set("pass", "quant");
            set("quantizer", "18");
            set("key-int-max", "60");
            set("option-string", "min-keyint=1");
        }
        "x265enc" => {
            set("speed-preset", "ultrafast");
            set("key-int-max", "60");
            set("option-string", "crf=18:min-keyint=1:open-gop=0");
        }
        "openh264enc" => {
            set("rate-control", "bitrate");
            set("bitrate", "40000000");
        }
        _ => {}
    }
}

/// The recording pipeline as a description. Placeholders:
/// `vin`/`ain` are where the device sources are linked; `vout` is where the
/// preview sink is linked.
pub fn describe(
    s: &Settings,
    encoder: &str,
    parser: &str,
    out: &Path,
    audio: bool,
    gpu_bake: bool,
) -> String {
    let decode = if s.mode.mjpeg() {
        "jpegparse ! jpegdec ! "
    } else {
        ""
    };
    let (rw, rh) = s.record_size(if parser == "h265parse" { 8192 } else { 4096 });
    let bake = s.bake && s.desqueeze.is_active();
    let scale = if !bake {
        String::new()
    } else if gpu_bake {
        format!("cudaupload ! cudaconvertscale ! video/x-raw(memory:CUDAMemory),width={rw},height={rh},pixel-aspect-ratio=1/1 ! ")
    } else {
        let g = s.desqueeze.geometry(s.mode.width, s.mode.height);
        let k = g.keep;
        let (l, t) = (k.x.round() as i32, k.y.round() as i32);
        let (r, b) = (
            (s.mode.width as f64 - k.x - k.w).round() as i32,
            (s.mode.height as f64 - k.y - k.h).round() as i32,
        );
        let crop = if l > 0 || t > 0 || r > 0 || b > 0 {
            format!("videocrop left={l} right={r} top={t} bottom={b} ! ")
        } else {
            String::new()
        };
        format!("{crop}videoscale ! video/x-raw,width={rw},height={rh},pixel-aspect-ratio=1/1 ! ")
    };
    let mut d = format!(
        "identity name=vin ! {caps} ! {decode}queue max-size-buffers=4 ! videoconvert ! tee name=t \
         t. ! queue leaky=downstream max-size-buffers=2 ! videoconvert ! identity name=vout \
         t. ! queue max-size-buffers=0 max-size-bytes=0 max-size-time=4000000000 ! {scale}videoconvert ! {encoder} name=enc ! {parser} ! queue ! mux. \
         matroskamux name=mux ! filesink name=out location=\"{out}\"",
        caps = s.mode.caps,
        out = out.display(),
    );
    if audio {
        d.push_str(
            " identity name=ain ! queue ! audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2 ! \
             level name=level interval=100000000 post-messages=true ! queue ! flacenc ! queue ! mux.",
        );
    }
    d
}

pub struct Recorder {
    pub pipeline: gst::Pipeline,
    pub path: Option<PathBuf>,
    started: std::time::Instant,
}

/// Build and start a pipeline: preview only (`record == false`) or
/// preview + recording. Sources are passed in (devices, or test sources).
pub fn start(
    settings: &Settings,
    video_src: gst::Element,
    audio_src: Option<gst::Element>,
    preview_sink: gst::Element,
    record: bool,
) -> Result<Recorder, String> {
    let available = crate::codecs::available_factories();
    let path = if record {
        std::fs::create_dir_all(&settings.out_dir)
            .map_err(|e| format!("can't create {}: {e}", settings.out_dir.display()))?;
        let stamp = glib_stamp();
        Some(settings.out_dir.join(format!("capture-{stamp}.mkv")))
    } else {
        None
    };
    let desc = if let Some(p) = &path {
        let (rw, _) = settings.record_size(8192);
        let (enc, parse) =
            pick_encoder(&available, rw).ok_or("no video encoder installed (see Codecs)")?;
        let g = settings
            .desqueeze
            .geometry(settings.mode.width, settings.mode.height);
        let no_crop = g.keep.w >= settings.mode.width as f64 - 0.5
            && g.keep.h >= settings.mode.height as f64 - 0.5;
        // GPU stretch only when nothing needs cropping (cudaconvertscale scales, it doesn't crop).
        let gpu_bake = settings.bake
            && no_crop
            && settings.desqueeze.is_active()
            && enc.starts_with("nv")
            && available.iter().any(|a| a == "cudaconvertscale")
            && available.iter().any(|a| a == "cudaupload");
        describe(settings, enc, parse, p, audio_src.is_some(), gpu_bake)
    } else {
        let decode = if settings.mode.mjpeg() {
            "jpegparse ! jpegdec ! "
        } else {
            ""
        };
        let mut d = format!(
            "identity name=vin ! {} ! {decode}queue leaky=downstream max-size-buffers=2 ! videoconvert ! identity name=vout",
            settings.mode.caps
        );
        if audio_src.is_some() {
            d.push_str(
                " identity name=ain ! queue ! audioconvert ! level name=level interval=100000000 post-messages=true ! fakesink sync=false",
            );
        }
        d
    };
    let pipeline = gst::parse::launch(&desc)
        .map_err(|e| format!("couldn't build the capture pipeline: {e}"))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| "not a pipeline")?;
    let link_into = |src: &gst::Element, name: &str| -> Result<(), String> {
        let target = pipeline.by_name(name).ok_or(format!("{name} missing"))?;
        pipeline.add(src).map_err(|e| e.to_string())?;
        src.link(&target)
            .map_err(|e| format!("can't connect the source: {e}"))
    };
    link_into(&video_src, "vin")?;
    if let Some(a) = &audio_src {
        link_into(a, "ain")?;
    }
    let vout = pipeline.by_name("vout").ok_or("vout missing")?;
    if preview_sink.find_property("sync").is_some() {
        preview_sink.set_property("sync", false);
    }
    pipeline.add(&preview_sink).map_err(|e| e.to_string())?;
    vout.link(&preview_sink)
        .map_err(|e| format!("preview: {e}"))?;
    if let Some(enc) = pipeline.by_name("enc") {
        configure_live_encoder(&enc);
    }
    // Lens tag: so the file lands on the timeline already desqueezed.
    if let (Some(mux), true) = (pipeline.by_name("mux"), record) {
        if let Ok(setter) = mux.dynamic_cast::<gst::TagSetter>() {
            if !(settings.bake && settings.desqueeze.is_active()) && settings.desqueeze.factor > 1.0
            {
                setter.add_tag::<gst::tags::Comment>(
                    &crate::anamorphic::to_tag(&settings.desqueeze).as_str(),
                    gst::TagMergeMode::Replace,
                );
            }
            setter
                .add_tag::<gst::tags::Title>(&"Phosphor Film capture", gst::TagMergeMode::Replace);
            setter.add_tag::<gst::tags::Encoder>(
                &concat!("Phosphor Film ", env!("CARGO_PKG_VERSION")),
                gst::TagMergeMode::Replace,
            );
        }
    }
    pipeline
        .set_state(gst::State::Playing)
        .map_err(|_| "the capture device didn't start (is another app using it?)".to_string())?;
    Ok(Recorder {
        pipeline,
        path,
        started: std::time::Instant::now(),
    })
}

fn glib_stamp() -> String {
    gst::glib::DateTime::now_local()
        .and_then(|d| d.format("%Y%m%d-%H%M%S"))
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "now".into())
}

impl Recorder {
    pub fn elapsed(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    pub fn file_size(&self) -> u64 {
        self.path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0)
    }

    /// Drain bus messages: latest audio peak (dB), and any error.
    pub fn poll(&self) -> (Option<f64>, Option<String>) {
        let mut peak = None;
        let mut err = None;
        if let Some(bus) = self.pipeline.bus() {
            while let Some(msg) = bus.pop() {
                match msg.view() {
                    gst::MessageView::Element(e) => {
                        if let Some(s) = e.structure() {
                            if s.name() == "level" {
                                if let Ok(arr) = s.get::<gst::glib::ValueArray>("peak") {
                                    peak = arr
                                        .iter()
                                        .filter_map(|v| v.get::<f64>().ok())
                                        .reduce(f64::max);
                                }
                            }
                        }
                    }
                    gst::MessageView::Error(e) => err = Some(e.error().to_string()),
                    _ => {}
                }
            }
        }
        (peak, err)
    }

    /// Stop cleanly so the file is complete; returns (file, seconds).
    pub fn stop(self) -> Result<Option<(PathBuf, f64)>, String> {
        let secs = self.elapsed();
        self.pipeline.send_event(gst::event::Eos::new());
        let mut error = None;
        if let Some(bus) = self.pipeline.bus() {
            if let Some(msg) = bus.timed_pop_filtered(
                gst::ClockTime::from_seconds(15),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            ) {
                if let gst::MessageView::Error(e) = msg.view() {
                    error = Some(e.error().to_string());
                }
            }
        }
        let _ = self.pipeline.set_state(gst::State::Null);
        if let Some(e) = error {
            return Err(e);
        }
        Ok(self.path.map(|p| (p, secs)))
    }
}

/// Human list for `--list-capture-devices`.
pub fn report() -> String {
    let (v, a) = list_devices();
    let mut s = String::from("Video sources (capture cards, cameras):\n");
    if v.is_empty() {
        s.push_str("  none found\n");
    }
    for d in &v {
        s.push_str(&format!("  {}\n", d.name));
        for m in d.modes.iter().take(12) {
            s.push_str(&format!("      {}\n", m.label()));
        }
        if d.modes.len() > 12 {
            s.push_str(&format!("      … {} more\n", d.modes.len() - 12));
        }
    }
    s.push_str("Sound sources:\n");
    if a.is_empty() {
        s.push_str("  none found\n");
    }
    for d in &a {
        s.push_str(&format!("  {}\n", d.name));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            gst::init().unwrap();
        });
    }

    #[test]
    fn modes_sorted_and_deduplicated() {
        init();
        let caps: gst::Caps =
            "video/x-raw,format=YUY2,width=1920,height=1080,framerate={ 60/1, 30/1 }; \
             image/jpeg,width=3840,height=2160,framerate=30/1; \
             video/x-raw,format=YUY2,width=1920,height=1080,framerate=60/1; \
             video/x-h264,width=1920,height=1080,framerate=30/1"
                .parse()
                .unwrap();
        let m = modes_from_caps(&caps);
        assert_eq!(m.len(), 3, "{m:?}");
        assert_eq!((m[0].width, m[0].format.as_str()), (3840, "MJPEG"));
        assert_eq!((m[1].width, m[1].fps_num), (1920, 60));
        assert!(m[0].caps.starts_with("image/jpeg"));
    }

    #[test]
    fn record_size_bakes_and_respects_limits() {
        let mode = Mode {
            width: 3840,
            height: 2160,
            fps_num: 30,
            fps_den: 1,
            format: "NV12".into(),
            caps: String::new(),
        };
        let d = Desqueeze {
            factor: 1.33,
            ..Default::default()
        };
        let mut s = Settings {
            mode,
            desqueeze: d,
            bake: false,
            out_dir: "/tmp".into(),
        };
        assert_eq!(s.record_size(4096), (3840, 2160));
        s.bake = true;
        assert_eq!(s.record_size(8192), (5106, 2160));
        assert_eq!(s.record_size(4096).0, 4096);
        assert!((s.preview_aspect() - 2.364).abs() < 0.01);
    }

    #[test]
    fn encoder_choice() {
        let av = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            pick_encoder(&av(&["nvh264enc", "h264parse", "x264enc"]), 1920),
            Some(("nvh264enc", "h264parse"))
        );
        // AMD and Intel.
        assert_eq!(
            pick_encoder(&av(&["vah264enc", "h264parse", "x264enc"]), 1920),
            Some(("vah264enc", "h264parse"))
        );
        // 5106 wide: H.264 can't, so HEVC.
        assert_eq!(
            pick_encoder(
                &av(&["nvh264enc", "h264parse", "x265enc", "h265parse"]),
                5106
            ),
            Some(("x265enc", "h265parse"))
        );
        assert_eq!(pick_encoder(&av(&["x264enc"]), 1920), None);
    }
}
