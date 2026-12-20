// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Turning the project into a GStreamer Editing Services (GES) timeline, for
//! preview and for export.
//!
//! The project (`project.rs`) is the truth. After every edit the GES layers
//! are cleared and rebuilt from it; for beginner-sized projects that takes
//! milliseconds and it means the preview can never disagree with the saved
//! file. Layout:
//!
//!   layer 0  video track clips (camera files with their sound, pictures, titles)
//!   layer 1..4  audio tracks A1-A4 (sound only)
//!   layer 5  narration
//!
//! Desqueeze is done by placing each clip on the canvas (GES posx/posy/
//! width/height); the grade is a GES effect wrapping our `phosphorgrade`
//! element (GPU) or `phosphorgradecpu` (CPU fallback).

use crate::desqueeze;
use crate::export::Plan;
use crate::project::{Clip, ClipKind, Project, TrackRef};
use crate::titles::{TitleKind, VAlign};
use ges::prelude::*;
use gst_controller::prelude::*;

pub fn ns(s: f64) -> gst::ClockTime {
    gst::ClockTime::from_nseconds((s.max(0.0) * 1e9).round() as u64)
}

pub fn secs(t: gst::ClockTime) -> f64 {
    t.nseconds() as f64 / 1e9
}

/// How the canvas maps onto the output frame (export letterboxing).
#[derive(Clone, Copy, Debug)]
struct Frame {
    out_h: u32,
    sx: f64,
    sy: f64,
    off_x: f64,
    off_y: f64,
}

impl Frame {
    /// `par` > 1 means output pixels are shown `par` times wider than tall
    /// (anamorphic "keep recorded pixels" export).
    fn new(canvas_w: u32, canvas_h: u32, out_w: u32, out_h: u32, par: f64) -> Frame {
        let shown_w = out_w as f64 * par;
        let s = (shown_w / canvas_w as f64).min(out_h as f64 / canvas_h as f64);
        let sx = s / par;
        let sy = s;
        Frame {
            out_h,
            sx,
            sy,
            off_x: (out_w as f64 - canvas_w as f64 * sx) / 2.0,
            off_y: (out_h as f64 - canvas_h as f64 * sy) / 2.0,
        }
    }
}

pub struct Engine {
    pub timeline: ges::Timeline,
    pub pipeline: ges::Pipeline,
    video_track: ges::VideoTrack,
    _audio_track: ges::AudioTrack,
    pub gpu_grade: bool,
    /// Output size of the video track (preview may be smaller than the canvas).
    out: (u32, u32),
    /// Output pixel aspect ratio (1.0 except "keep recorded pixels").
    par: f64,
}

impl Engine {
    /// `out` = size frames are produced at. For preview this is the canvas
    /// scaled down to the preview quality; for export the plan's size.
    pub fn new(gpu_grade: bool) -> Result<Engine, String> {
        let timeline = ges::Timeline::new();
        let video_track = ges::VideoTrack::new();
        let audio_track = ges::AudioTrack::new();
        timeline
            .add_track(&video_track)
            .map_err(|e| e.to_string())?;
        timeline
            .add_track(&audio_track)
            .map_err(|e| e.to_string())?;
        audio_track.set_restriction_caps(
            &gst::Caps::builder("audio/x-raw")
                .field("rate", 48000i32)
                .field("channels", 2i32)
                .build(),
        );
        let pipeline = ges::Pipeline::new();
        pipeline
            .set_timeline(&timeline)
            .map_err(|e| e.to_string())?;
        Ok(Engine {
            timeline,
            pipeline,
            video_track,
            _audio_track: audio_track,
            gpu_grade,
            out: (1920, 1080),
            par: 1.0,
        })
    }

    pub fn set_output(&mut self, w: u32, h: u32, fps_num: i32, fps_den: i32) {
        self.set_output_par(w, h, fps_num, fps_den, 1.0);
    }

    pub fn set_output_par(&mut self, w: u32, h: u32, fps_num: i32, fps_den: i32, par: f64) {
        self.out = (w, h);
        self.par = par;
        // The timeline itself always runs square-pixel: given a pixel aspect
        // the compositor does its own aspect maths and resamples. The
        // squeeze is done by placement (Frame) and the flag is added after
        // the encoder (see `render`).
        self.video_track.set_restriction_caps(
            &gst::Caps::builder("video/x-raw")
                .field("width", w as i32)
                .field("height", h as i32)
                .field("framerate", gst::Fraction::new(fps_num, fps_den))
                .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
                .build(),
        );
    }

    /// Replace everything on the GES timeline with `p`.
    pub fn rebuild(&mut self, p: &Project) -> Result<(), String> {
        for l in self.timeline.layers() {
            let _ = self.timeline.remove_layer(&l);
        }
        let frame = Frame::new(
            p.canvas.width,
            p.canvas.height,
            self.out.0,
            self.out.1,
            self.par,
        );
        let tracks: Vec<TrackRef> = Project::all_tracks();
        for t in tracks {
            let layer = self.timeline.append_layer();
            layer.set_auto_transition(false);
            let track = p.track(t);
            for c in &track.clips {
                let vol = if track.muted {
                    0.0
                } else {
                    track.volume * c.volume
                };
                if let Err(e) = self.add_clip(&layer, t, c, p, frame, vol) {
                    // One unreadable file shouldn't stop the rest from playing.
                    eprintln!("phosphor-film: skipped clip {} ({}): {e}", c.id, c.name());
                }
            }
        }
        self.timeline.commit();
        Ok(())
    }

    fn add_clip(
        &self,
        layer: &ges::Layer,
        t: TrackRef,
        c: &Clip,
        p: &Project,
        frame: Frame,
        vol: f64,
    ) -> Result<(), String> {
        match &c.kind {
            ClipKind::Media {
                path,
                has_video,
                has_audio,
                src_w,
                src_h,
                ..
            } => {
                let uri = crate::media::to_uri(std::path::Path::new(path));
                let clip = ges::UriClip::new(&uri).map_err(|e| e.to_string())?;
                let mut formats = ges::TrackType::empty();
                if *has_video && t == TrackRef::Video {
                    formats |= ges::TrackType::VIDEO;
                }
                if *has_audio && !c.muted && vol > 0.0 {
                    formats |= ges::TrackType::AUDIO;
                }
                if formats.is_empty() {
                    return Ok(());
                }
                clip.set_supported_formats(formats);
                set_times(clip.upcast_ref(), c)?;
                layer.add_clip(&clip).map_err(|e| e.to_string())?;
                if formats.contains(ges::TrackType::VIDEO) {
                    self.place(clip.upcast_ref(), &c.desqueeze, *src_w, *src_h, p, frame);
                    self.add_grade(clip.upcast_ref(), c)?;
                }
                if formats.contains(ges::TrackType::AUDIO) {
                    let _ = clip.set_child_property("volume", vol.to_value());
                }
            }
            ClipKind::Image { path, src_w, src_h } => {
                let uri = crate::media::to_uri(std::path::Path::new(path));
                let clip = ges::UriClip::new(&uri).map_err(|e| e.to_string())?;
                clip.set_supported_formats(ges::TrackType::VIDEO);
                // Stills have no source time: inpoint must be 0.
                clip.set_start(ns(c.start));
                clip.set_duration(ns(c.duration));
                layer.add_clip(&clip).map_err(|e| e.to_string())?;
                // Pictures fit inside the frame (bars), they aren't cropped.
                let pl = desqueeze::place(
                    &c.desqueeze,
                    *src_w,
                    *src_h,
                    p.canvas.width,
                    p.canvas.height,
                    false,
                );
                self.set_placement(clip.upcast_ref(), pl, frame);
                self.add_grade(clip.upcast_ref(), c)?;
            }
            ClipKind::Title(spec) => {
                let clip = ges::TitleClip::new().ok_or("GES title clips unavailable")?;
                clip.set_start(ns(c.start));
                clip.set_duration(ns(c.duration));
                layer.add_clip(&clip).map_err(|e| e.to_string())?;
                let h = frame.out_h;
                let _ = clip.set_child_property("text", spec.text.to_value());
                let _ = clip.set_child_property(
                    "font-desc",
                    spec.font_desc((h as f64 * 1.0) as u32).to_value(),
                );
                let _ = clip.set_child_property("color", spec.color.to_value());
                let _ = clip.set_child_property("foreground-color", spec.background.to_value());
                set_enum_child(
                    clip.upcast_ref(),
                    "halignment",
                    match spec.halign {
                        crate::titles::HAlign::Left => "left",
                        crate::titles::HAlign::Center => "center",
                        crate::titles::HAlign::Right => "right",
                    },
                );
                let valign = if spec.kind == TitleKind::Credits {
                    "top"
                } else {
                    match spec.valign {
                        VAlign::Top => "top",
                        VAlign::Center => "center",
                        VAlign::Bottom => "bottom",
                    }
                };
                set_enum_child(clip.upcast_ref(), "valignment", valign);
                self.animate_title(clip.upcast_ref(), spec, c.duration, h)?;
            }
        }
        Ok(())
    }

    fn place(
        &self,
        clip: &ges::Clip,
        d: &desqueeze::Desqueeze,
        src_w: u32,
        src_h: u32,
        p: &Project,
        frame: Frame,
    ) {
        if src_w == 0 || src_h == 0 {
            return;
        }
        let pl = desqueeze::place(d, src_w, src_h, p.canvas.width, p.canvas.height, true);
        self.set_placement(clip, pl, frame);
    }

    fn set_placement(&self, clip: &ges::Clip, pl: desqueeze::Placement, f: Frame) {
        let x = (pl.posx as f64 * f.sx + f.off_x).round() as i32;
        let y = (pl.posy as f64 * f.sy + f.off_y).round() as i32;
        let w = (pl.width as f64 * f.sx).round().max(1.0) as i32;
        let h = (pl.height as f64 * f.sy).round().max(1.0) as i32;
        let _ = clip.set_child_property("posx", x.to_value());
        let _ = clip.set_child_property("posy", y.to_value());
        let _ = clip.set_child_property("width", w.to_value());
        let _ = clip.set_child_property("height", h.to_value());
    }

    fn add_grade(&self, clip: &ges::Clip, c: &Clip) -> Result<(), String> {
        if c.grade.is_neutral() {
            return Ok(());
        }
        let fx = ges::Effect::new(crate::gstplugin::grade_bin(self.gpu_grade))
            .map_err(|e| e.to_string())?;
        clip.add(&fx).map_err(|e| e.to_string())?;
        let json = serde_json::to_string(&c.grade).unwrap_or_default();
        ges::prelude::TimelineElementExtManual::set_child_property(&fx, "params", json.to_value())
            .map_err(|e| format!("grade effect: {e}"))?;
        Ok(())
    }

    fn animate_title(
        &self,
        clip: &ges::Clip,
        spec: &crate::titles::TitleSpec,
        dur: f64,
        h: u32,
    ) -> Result<(), String> {
        let k = spec.keyframes(dur);
        let base_y = if spec.kind == TitleKind::Credits {
            0.0
        } else {
            match spec.valign {
                VAlign::Top => 0.1,
                VAlign::Center => 0.5,
                VAlign::Bottom => 0.85,
            }
        };
        let source = clip
            .find_track_element(None::<&ges::Track>, ges::TitleSource::static_type())
            .ok_or("title has no source")?;
        if k.ypos.len() > 1 || (k.ypos[0].1 - base_y).abs() > 1e-6 {
            // GES doesn't expose textoverlay's `deltay` as a child property,
            // so bind the keyframes on the textoverlay element itself.
            // Times are the title's own time (it starts at 0).
            let (overlay, _) = ges::prelude::TimelineElementExt::lookup_child(&source, "text")
                .ok_or("title has no text element")?;
            let overlay = overlay
                .downcast::<gst::Element>()
                .map_err(|_| "title text isn't an element".to_string())?;
            let cs = gst_controller::InterpolationControlSource::new();
            cs.set_mode(gst_controller::InterpolationMode::Linear);
            for (t, y) in &k.ypos {
                cs.set(ns(*t), (y - base_y) * h as f64);
            }
            let binding =
                gst_controller::DirectControlBinding::new_absolute(&overlay, "deltay", &cs);
            overlay
                .add_control_binding(&binding)
                .map_err(|e| format!("title motion: {e}"))?;
        }
        if !k.alpha.is_empty() {
            let fx = ges::Effect::new("alpha").map_err(|e| e.to_string())?;
            clip.add(&fx).map_err(|e| e.to_string())?;
            let cs = gst_controller::InterpolationControlSource::new();
            cs.set_mode(gst_controller::InterpolationMode::Linear);
            for (t, a) in &k.alpha {
                cs.set(ns(*t), *a);
            }
            if !fx.set_control_source(&cs, "alpha", "direct") {
                return Err("title fade couldn't be attached".into());
            }
        }
        Ok(())
    }

    pub fn play(&self) {
        let _ = self.pipeline.set_state(gst::State::Playing);
    }

    pub fn pause(&self) {
        let _ = self.pipeline.set_state(gst::State::Paused);
    }

    pub fn stop(&self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }

    /// `accurate` = exact frame (slower); false while dragging the playhead.
    pub fn seek(&self, t: f64, accurate: bool) {
        let flags = if accurate {
            gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE
        } else {
            gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_NEAREST
        };
        let _ = self.pipeline.seek_simple(flags, ns(t));
    }

    pub fn position(&self) -> Option<f64> {
        self.pipeline.query_position::<gst::ClockTime>().map(secs)
    }

    pub fn is_playing(&self) -> bool {
        self.pipeline.current_state() == gst::State::Playing
    }
}

fn set_times(clip: &ges::Clip, c: &Clip) -> Result<(), String> {
    clip.set_inpoint(ns(c.inpoint));
    clip.set_duration(ns(c.duration));
    clip.set_start(ns(c.start));
    Ok(())
}

/// Set an enum child property by its nick ("center", "top", ...).
fn set_enum_child(el: &ges::TimelineElement, name: &str, nick: &str) {
    if let Some((child, _pspec)) = el.lookup_child(name) {
        child.set_property_from_str(name, nick);
    }
}

/// Encoder settings we apply when the encoder appears inside the render
/// pipeline (more reliable across GStreamer versions than profile
/// properties, and each one is only set if that encoder has it).
fn configure_encoder(el: &gst::Element, plan: &Plan) {
    let Some(f) = el.factory() else { return };
    let name = f.name();
    let set = |k: &str, v: &str| {
        if el.find_property(k).is_some() {
            el.set_property_from_str(k, v);
        }
    };
    let gop = "48";
    if name == plan.video_factory.as_str() {
        match (name.as_str(), plan.video_kbps, plan.constant_quality) {
            ("nvh264enc" | "nvh265enc", Some(k), _) => {
                set("rc-mode", "vbr");
                set("bitrate", &k.to_string());
                set("max-bitrate", &(k * 3 / 2).to_string());
                set("preset", "hq");
                set("gop-size", gop);
            }
            ("nvh264enc" | "nvh265enc", None, Some(q)) => {
                set("rc-mode", "vbr");
                set("const-quality", &q.to_string());
                set("bitrate", "0");
                set("preset", "hq");
                set("gop-size", gop);
            }
            ("nvcudah264enc" | "nvcudah265enc", Some(k), _) => {
                set("rate-control", "vbr");
                set("bitrate", &k.to_string());
                set("gop-size", gop);
            }
            ("nvcudah264enc" | "nvcudah265enc", None, Some(q)) => {
                set("rate-control", "vbr");
                set("const-quality", &q.to_string());
                set("gop-size", gop);
            }
            ("x264enc", Some(k), _) => {
                set("pass", "pass1");
                set("pass", "cbr");
                set("bitrate", &k.to_string());
                set("speed-preset", "slow");
                set("key-int-max", gop);
                if plan.extension == "m2ts" {
                    set(
                        "option-string",
                        "bluray-compat=1:level=4.1:vbv-maxrate=40000:vbv-bufsize=30000:slices=4",
                    );
                }
            }
            ("x264enc", None, Some(q)) => {
                set("pass", "quant");
                set("quantizer", &q.to_string());
                set("speed-preset", "slow");
            }
            ("x265enc", Some(k), _) => {
                set("bitrate", &k.to_string());
                set("speed-preset", "slow");
            }
            ("x265enc", None, Some(q)) => {
                set("option-string", &format!("crf={q}"));
                set("speed-preset", "slow");
            }
            ("vah264enc" | "vah265enc", Some(k), _) => {
                set("rate-control", "vbr");
                set("bitrate", &k.to_string());
            }
            ("vah264enc" | "vah265enc", None, Some(q)) => {
                set("rate-control", "cqp");
                set("qpi", &q.to_string());
            }
            _ => {}
        }
    } else if name == plan.audio_factory.as_str() {
        let bps = plan.audio_kbps * 1000;
        set("bitrate", &bps.to_string());
    } else if name == "mpegtsmux" && plan.extension == "m2ts" {
        set("m2ts-mode", "true");
    }
}

/// Configure an encoder/muxer once (guarded so it isn't done twice) and,
/// for keep-recorded-pixels exports, flag the encoder's input aspect.
fn prepare_element(el: &gst::Element, plan: &Plan) {
    let Some(f) = el.factory() else { return };
    let name = f.name();
    let interesting = name == plan.video_factory.as_str()
        || name == plan.audio_factory.as_str()
        || (name.ends_with("mux") && !name.contains("demux"));
    if !interesting {
        return;
    }
    unsafe {
        if el.data::<bool>("pf-configured").is_some() {
            return;
        }
        el.set_data("pf-configured", true);
    }
    if std::env::var_os("PF_DEBUG_ENC").is_some() {
        eprintln!("phosphor-film: configuring {name}");
    }
    configure_encoder(el, plan);
    if let Some(par) = plan.pixel_aspect {
        let frac = gst::Fraction::approximate_f64(par).unwrap_or(gst::Fraction::new(1, 1));
        if name.ends_with("mux") {
            // The container's display size: Matroska stores it from the
            // video pad's caps, and every player honours it.
            el.connect_pad_added(move |_, pad| {
                if pad.name().starts_with("video") {
                    flag_pixel_aspect(pad, par);
                }
            });
            for pad in el.sink_pads() {
                if pad.name().starts_with("video") {
                    flag_pixel_aspect(&pad, par);
                }
            }
        } else if name == "x264enc" || name == "x265enc" {
            // Also in the bitstream (VUI sample aspect ratio) where the
            // encoder lets us set it.
            // ":" separates options here, so use x264/x265's "w/h" form.
            let sar = format!("sar={}/{}", frac.numer(), frac.denom());
            let cur: String = el.property("option-string");
            let joined = if cur.is_empty() {
                sar
            } else {
                format!("{cur}:{sar}")
            };
            el.set_property("option-string", joined);
        }
    }
}

/// Mark a pad's raw video as anamorphic: rewrite its caps to carry the
/// pixel aspect ratio, which the parser and muxer then store (H.264/HEVC
/// SAR and Matroska display size). The pixels themselves are untouched.
fn flag_pixel_aspect(pad: &gst::Pad, par: f64) {
    let frac = gst::Fraction::approximate_f64(par).unwrap_or(gst::Fraction::new(1, 1));
    pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
        if let Some(gst::PadProbeData::Event(ev)) = &info.data {
            if let gst::EventView::Caps(c) = ev.view() {
                let mut caps = c.caps().to_owned();
                {
                    let caps = caps.make_mut();
                    for s in caps.iter_mut() {
                        s.set("pixel-aspect-ratio", frac);
                    }
                }
                info.data = Some(gst::PadProbeData::Event(gst::event::Caps::new(&caps)));
            }
        }
        gst::PadProbeReturn::Ok
    });
}

pub fn encoding_profile(plan: &Plan) -> gst_pbutils::EncodingContainerProfile {
    let video =
        gst_pbutils::EncodingVideoProfile::builder(&gst::Caps::from_str(&plan.video_caps).unwrap())
            .preset_name(&plan.video_factory)
            .presence(0)
            .build();
    let audio =
        gst_pbutils::EncodingAudioProfile::builder(&gst::Caps::from_str(&plan.audio_caps).unwrap())
            .preset_name(&plan.audio_factory)
            .presence(0)
            .build();
    gst_pbutils::EncodingContainerProfile::builder(
        &gst::Caps::from_str(&plan.container_caps).unwrap(),
    )
    .name("phosphor-film")
    .add_profile(video)
    .add_profile(audio)
    .build()
}

use std::str::FromStr;

/// Progress of an export, sent to the UI.
#[derive(Clone, Debug)]
pub enum RenderEvent {
    Progress(f64),
    Done,
    Failed(String),
}

/// Build a full-resolution timeline and render it to `out_path`.
/// Returns the engine (keep it alive until Done/Failed) and the bus to watch.
pub fn render(
    p: &Project,
    plan: &Plan,
    out_path: &std::path::Path,
    gpu_grade: bool,
) -> Result<Engine, String> {
    // encodebin only considers encoders with a rank; some good ones (e.g.
    // avenc_aac, avenc_ac3) have none, so rank the chosen pair for this run.
    for f in [&plan.video_factory, &plan.audio_factory] {
        if let Some(fac) = gst::ElementFactory::find(f) {
            if fac.rank() < gst::Rank::PRIMARY {
                fac.set_rank(gst::Rank::PRIMARY);
            }
        }
    }
    let mut eng = Engine::new(gpu_grade)?;
    eng.set_output_par(
        plan.width,
        plan.height,
        p.canvas.fps_num,
        p.canvas.fps_den,
        plan.pixel_aspect.unwrap_or(1.0),
    );
    eng.rebuild(p)?;
    // Hook encoder set-up BEFORE the render settings: GES builds encodebin
    // (encoder, muxer) while applying them, so a hook connected afterwards
    // never sees them (0.1.0 bug: bitrates were silently left at defaults).
    let plan2 = plan.clone();
    eng.pipeline
        .connect_deep_element_added(move |_, _, el| prepare_element(el, &plan2));
    let uri = crate::media::to_uri(out_path);
    let profile = encoding_profile(plan);
    eng.pipeline
        .set_render_settings(&uri, &profile)
        .map_err(|e| format!("export settings refused: {e}"))?;
    eng.pipeline
        .set_mode(ges::PipelineFlags::RENDER)
        .map_err(|e| format!("couldn't switch to export: {e}"))?;
    // And catch anything created before the hook could fire.
    for el in eng.pipeline.iterate_recurse().into_iter().flatten() {
        prepare_element(&el, plan);
    }
    Ok(eng)
}

/// Run an export to completion on the current thread (used by `--export`
/// and the tests). The GUI drives `render` from its main loop instead.
pub fn render_blocking(
    p: &Project,
    plan: &Plan,
    out_path: &std::path::Path,
    gpu_grade: bool,
    mut progress: impl FnMut(f64),
) -> Result<(), String> {
    let eng = render(p, plan, out_path, gpu_grade)?;
    eng.pipeline
        .set_state(gst::State::Playing)
        .map_err(|e| format!("export didn't start: {e}"))?;
    let bus = eng.pipeline.bus().ok_or("no bus")?;
    let total = p.duration().max(0.001);
    loop {
        if let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(250)) {
            match msg.view() {
                gst::MessageView::Eos(_) => break,
                gst::MessageView::Error(e) => {
                    eng.stop();
                    return Err(format!(
                        "{} ({})",
                        e.error(),
                        e.debug().map(|d| d.to_string()).unwrap_or_default()
                    ));
                }
                _ => {}
            }
        }
        if let Some(pos) = eng.position() {
            progress((pos / total).clamp(0.0, 1.0));
        }
    }
    eng.stop();
    progress(1.0);
    Ok(())
}
