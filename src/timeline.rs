// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Turning the project into a GStreamer Editing Services (GES) timeline, for
//! preview and for export.
//!
//! The project (`project.rs`) is the truth. After every edit a new GES
//! timeline is built from it (see `Engine::rebuild`), so the preview can
//! never disagree with the saved file. Layers, top first:
//!
//!   captions · overlay 2 · overlay 1 · video (one layer per overlapping
//!   scene, each with its background below) · audio 1-4 · narration
//!
//! Desqueeze is done by placing each clip on the canvas (GES posx/posy/
//! width/height); the grade is a GES effect wrapping our `phosphorgrade`
//! element (GPU) or `phosphorgradecpu` (CPU fallback).

use crate::export::Plan;
use crate::fx::{Ramp, TransitionKind};
use crate::project::{Clip, ClipKind, Project, TrackRef};
use crate::titles::{TitleKind, VAlign};
use ges::prelude::*;
use gst_controller::prelude::*;

pub fn ns(s: f64) -> gst::ClockTime {
    gst::ClockTime::from_nseconds((s.max(0.0) * 1e9).round() as u64)
}

/// A picture's place on the timeline: the exact time GStreamer gives the
/// nearest frame of the output (it rounds down). Pictures that touch share
/// the very same nanosecond, so no black frame can slip in between.
fn on_frame(t: f64, fps: (i32, i32)) -> gst::ClockTime {
    let (n, d) = (fps.0.max(1) as u128, fps.1.max(1) as u128);
    let k = (t.max(0.0) * n as f64 / d as f64).round() as u128;
    gst::ClockTime::from_nseconds((k * 1_000_000_000 * d / n) as u64)
}

/// A scene that begins on a rounded-down time can end with one picture too
/// many, a nanosecond long, right before the next scene. Drop those.
fn drop_slivers(track: &ges::VideoTrack) {
    let watch = |pad: &gst::Pad| {
        pad.add_probe(gst::PadProbeType::BUFFER, |_, info| {
            let sliver = info
                .buffer()
                .and_then(|b| b.duration())
                .is_some_and(|d| d < gst::ClockTime::from_useconds(500));
            if sliver {
                gst::PadProbeReturn::Drop
            } else {
                gst::PadProbeReturn::Ok
            }
        });
    };
    let pads = track.src_pads();
    pads.iter().for_each(watch);
    if pads.is_empty() {
        track.connect_pad_added(move |_, pad| {
            if pad.direction() == gst::PadDirection::Src {
                watch(pad);
            }
        });
    }
}

pub fn secs(t: gst::ClockTime) -> f64 {
    t.nseconds() as f64 / 1e9
}

/// How the canvas maps onto the output frame (export letterboxing).
#[derive(Clone, Copy, Debug)]
struct Frame {
    out_w: u32,
    out_h: u32,
    sx: f64,
    sy: f64,
    off_x: f64,
    off_y: f64,
}

impl Frame {
    /// What text sizes are a share of: the height, or the width of a
    /// vertical film, so words keep their size against the screen.
    fn text_unit(&self) -> u32 {
        self.out_h
            .min((self.out_w as f64 * self.sy / self.sx) as u32)
    }

    /// `par` > 1 means output pixels are shown `par` times wider than tall
    /// (anamorphic "keep recorded pixels" export).
    fn new(canvas_w: u32, canvas_h: u32, out_w: u32, out_h: u32, par: f64) -> Frame {
        let shown_w = out_w as f64 * par;
        let s = (shown_w / canvas_w as f64).min(out_h as f64 / canvas_h as f64);
        let sx = s / par;
        let sy = s;
        Frame {
            out_w,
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
    audio_track: ges::AudioTrack,
    /// Names of clips the last rebuild couldn't use.
    pub skipped: Vec<String>,
    /// False for sound-only exports: pictures aren't even decoded.
    pub want_video: bool,
    /// False for GIFs.
    pub want_audio: bool,
    /// Exports write to the first path and are renamed to the second.
    target: Option<(std::path::PathBuf, std::path::PathBuf)>,
    /// Files GES has already failed to open: not tried again.
    pub bad: std::collections::HashSet<String>,
    pub gpu_grade: bool,
    /// Output size of the video track (preview may be smaller than the canvas).
    out: (u32, u32),
    fps: (i32, i32),
    /// Has a timeline been built on this pipeline before?
    used: bool,
    /// Output pixel aspect ratio (1.0 except "keep recorded pixels").
    par: f64,
    /// Smooth copies to play in place of heavy files: original path to
    /// (copy, its width, its height). Only the viewer is given any; exports
    /// always read the originals.
    pub copies: std::collections::HashMap<String, (std::path::PathBuf, u32, u32)>,
}

impl Engine {
    /// `out` = size frames are produced at. For preview this is the canvas
    /// scaled down to the preview quality; for export the plan's size.
    pub fn new(gpu_grade: bool) -> Result<Engine, String> {
        Engine::with_tracks(gpu_grade, true, true)
    }

    fn with_tracks(gpu_grade: bool, picture: bool, sound: bool) -> Result<Engine, String> {
        let timeline = ges::Timeline::new();
        let video_track = ges::VideoTrack::new();
        let audio_track = ges::AudioTrack::new();
        if picture {
            timeline
                .add_track(&video_track)
                .map_err(|e| e.to_string())?;
        }
        if sound {
            timeline
                .add_track(&audio_track)
                .map_err(|e| e.to_string())?;
        }
        audio_track.set_restriction_caps(
            &gst::Caps::builder("audio/x-raw")
                .field("rate", 48000i32)
                .field("channels", 2i32)
                .build(),
        );
        drop_slivers(&video_track);
        let pipeline = ges::Pipeline::new();
        crate::media::tame_decoders(&pipeline);
        pipeline
            .set_timeline(&timeline)
            .map_err(|e| e.to_string())?;
        Ok(Engine {
            timeline,
            pipeline,
            video_track,
            audio_track,
            skipped: Vec::new(),
            bad: Default::default(),
            want_video: picture,
            want_audio: sound,
            target: None,
            gpu_grade,
            out: (1920, 1080),
            fps: (24, 1),
            used: false,
            par: 1.0,
            copies: Default::default(),
        })
    }

    /// The size the next `rebuild` should use. The running pipeline is left
    /// alone.
    pub fn resize_next(&mut self, w: u32, h: u32, fps_num: i32, fps_den: i32) {
        if self.used {
            self.out = (w, h);
            self.fps = (fps_num, fps_den);
        } else {
            self.set_output(w, h, fps_num, fps_den);
        }
    }

    pub fn set_output(&mut self, w: u32, h: u32, fps_num: i32, fps_den: i32) {
        self.set_output_par(w, h, fps_num, fps_den, 1.0);
    }

    pub fn set_output_par(&mut self, w: u32, h: u32, fps_num: i32, fps_den: i32, par: f64) {
        self.out = (w, h);
        self.par = par;
        self.fps = (fps_num, fps_den);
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
    ///
    /// Every rebuild gets a new pipeline, and the old one is shut down first.
    /// GES can't be changed safely once it has run: its decoder threads walk
    /// the same lists, and on restart it plays the old, already freed clips
    /// for a moment before it takes the new ones (0.1 could crash during
    /// quick edits). Afterwards the pipeline is stopped: set it to Paused or
    /// Playing.
    pub fn rebuild(&mut self, p: &Project) -> Result<(), String> {
        // Films saved by 0.1 may have scenes that don't fit whole frames.
        let mut whole = p.clone();
        crate::edit::whole_frames(&mut whole);
        let p = &whole;
        if self.used {
            self.renew()?;
        }
        self.used = true;
        for l in self.timeline.layers() {
            let _ = self.timeline.remove_layer(&l);
        }
        self.skipped.clear();
        let frame = Frame::new(
            p.canvas.width,
            p.canvas.height,
            self.out.0,
            self.out.1,
            self.par,
        );
        self.add_captions(p, frame);
        for t in Project::all_tracks() {
            let track = p.track(t);
            let clips = &track.clips;
            // Clips that overlap (transitions) go on layers of their own,
            // each newcomer above the one it comes in over.
            let mut depth = vec![0usize; clips.len()];
            for i in 1..clips.len() {
                if clips[i - 1].end() - clips[i].start > 1e-6 {
                    depth[i] = depth[i - 1] + 1;
                }
            }
            let top = depth.iter().copied().max().unwrap_or(0);
            // A clip's background sits on a layer of its own, right below it.
            let step = if clips.iter().any(|c| c.fx.background.is_some()) {
                2
            } else {
                1
            };
            let layers: Vec<ges::Layer> = (0..(top + 1) * step)
                .map(|_| {
                    let l = self.timeline.append_layer();
                    l.set_auto_transition(false);
                    l
                })
                .collect();
            for (i, c) in clips.iter().enumerate() {
                let vol = if track.muted {
                    0.0
                } else {
                    track.volume * c.volume
                };
                let join = |a: Option<&Clip>, b: Option<&Clip>| -> Option<(TransitionKind, f64)> {
                    let (a, b) = (a?, b?);
                    let over = a.end() - b.start;
                    (t == TrackRef::Video && over > 1e-3)
                        .then(|| (b.fx.transition.unwrap_or(TransitionKind::Crossfade), over))
                };
                let coming = join(i.checked_sub(1).map(|k| &clips[k]), Some(c));
                let going = join(Some(c), clips.get(i + 1));
                let at = (top - depth[i]) * step;
                let done = self
                    .add_clip(&layers[at], t, c, p, frame, vol, coming, going)
                    .and_then(|_| match &c.fx.background {
                        Some(b) if self.want_video => {
                            self.add_background(&layers[at + 1], t, c, b, p, frame, coming, going)
                        }
                        _ => Ok(()),
                    });
                if let Err(e) = done {
                    // One unreadable file shouldn't stop the rest from playing.
                    eprintln!("phosphor-film: skipped clip {} ({}): {e}", c.id, c.name());
                    self.skipped.push(c.name());
                }
            }
        }
        self.timeline.commit();
        Ok(())
    }

    fn renew(&mut self) -> Result<(), String> {
        let sink = self
            .pipeline
            .property::<Option<gst::Element>>("video-sink")
            .filter(|_| self.want_video);
        let _ = self.pipeline.set_state(gst::State::Null);
        let _ = self.pipeline.state(gst::ClockTime::from_seconds(5));
        let mut fresh = Engine::with_tracks(self.gpu_grade, self.want_video, self.want_audio)?;
        if let Some(s) = sink {
            // The sink (and the picture it shows) moves to the new pipeline.
            self.pipeline
                .set_property("video-sink", None::<gst::Element>);
            if let Some(b) = s.parent().and_then(|p| p.downcast::<gst::Bin>().ok()) {
                let _ = b.remove(&s);
            }
            fresh.pipeline.set_property("video-sink", &s);
        }
        fresh.bad = std::mem::take(&mut self.bad);
        fresh.copies = std::mem::take(&mut self.copies);
        let (o, par) = (self.out, self.par);
        let (num, den) = self.fps;
        *self = fresh;
        self.set_output_par(o.0, o.1, num, den, par);
        Ok(())
    }

    fn open(&self, uri: &str) -> Result<ges::UriClip, String> {
        if self.bad.contains(uri) {
            return Err("this file can't be opened".into());
        }
        // One at a time. GES waits for the file in the program's main loop,
        // and with two threads in there, one picks up the other's file; GES
        // then counts wrong and ends the program (tests/threads.rs).
        static OPENING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
        ges::UriClip::new(uri).map_err(|e| e.to_string())
    }

    /// Burned-in captions: one see-through title per caption, above all else.
    fn add_captions(&mut self, p: &Project, frame: Frame) {
        let st = &p.caption_style;
        if !st.burn_in || p.captions.is_empty() {
            return;
        }
        let layer = self.timeline.append_layer();
        layer.set_auto_transition(false);
        let px = (st.size.clamp(0.02, 0.2) * frame.text_unit() as f64)
            .round()
            .max(8.0);
        let chars = (frame.out_w as f64 * 0.86 / (px * 0.52)) as usize;
        let mut free = 0.0;
        for (i, c) in p.captions.iter().enumerate() {
            // Layers can't hold two at once: a caption ends when the next begins.
            let start = c.start.max(free);
            let end = p
                .captions
                .get(i + 1)
                .map(|n| c.end.min(n.start.max(start)))
                .unwrap_or(c.end);
            if end - start < 0.04 {
                continue;
            }
            free = end;
            let Some(clip) = ges::TitleClip::new() else {
                return;
            };
            let (s, e) = (on_frame(start, self.fps), on_frame(end, self.fps));
            if e <= s {
                continue;
            }
            clip.set_start(s);
            clip.set_duration(e - s);
            if layer.add_clip(&clip).is_err() {
                continue;
            }
            let text = crate::captions::wrap(&c.text, chars.max(12));
            let _ = clip.set_child_property("text", plain(&text).to_value());
            let _ = clip.set_child_property(
                "font-desc",
                format!("{} Bold {px}px", st.font_family).to_value(),
            );
            let _ = clip.set_child_property("color", st.color.to_value());
            let _ = clip.set_child_property("foreground-color", 0u32.to_value());
            let el: &ges::TimelineElement = clip.upcast_ref();
            set_enum_child(el, "halignment", "center");
            set_enum_child(el, "valignment", "position");
            let _ = clip.set_child_property("ypos", st.position.clamp(0.0, 1.0).to_value());
            if let Some(o) = overlay_of(clip.upcast_ref()) {
                o.set_property("auto-resize", false);
                o.set_property("shaded-background", st.boxed);
                o.set_property_from_str("line-alignment", "center");
            }
        }
    }

    /// The picture or looped video behind a clip. Its fades and transitions
    /// are the clip's own, so the two always come and go together.
    #[allow(clippy::too_many_arguments)]
    fn add_background(
        &self,
        layer: &ges::Layer,
        t: TrackRef,
        c: &Clip,
        b: &crate::fx::Background,
        p: &Project,
        frame: Frame,
        coming: Option<(TransitionKind, f64)>,
        going: Option<(TransitionKind, f64)>,
    ) -> Result<(), String> {
        use crate::fx::Behind;
        let mut under = c.clone();
        under.muted = true;
        under.fx = crate::fx::ClipFx {
            speed: c.fx.speed,
            fade_in: c.fx.fade_in,
            fade_out: c.fx.fade_out,
            opacity: c.fx.opacity,
            fill: Some(true),
            ..Default::default()
        };
        under.fx.spatial.blur = b.blur;
        let (pieces, len) = match &b.what {
            Behind::Itself => {
                under.fx.rotate = c.fx.rotate;
                under.fx.flip_h = c.fx.flip_h;
                under.fx.flip_v = c.fx.flip_v;
                under.fx.crop = c.fx.crop;
                under.grade.key = None;
                (1, c.duration)
            }
            Behind::Picture { path, w, h } => {
                under.kind = ClipKind::Image {
                    path: path.clone(),
                    src_w: *w,
                    src_h: *h,
                };
                (1, c.duration)
            }
            Behind::Video { path, w, h, length } => {
                under.kind = ClipKind::Media {
                    path: path.clone(),
                    has_video: true,
                    has_audio: false,
                    src_w: *w,
                    src_h: *h,
                    src_duration: *length,
                };
                under.fx.speed = 1.0;
                let len = length.max(0.2);
                ((c.duration / len).ceil().clamp(1.0, 2000.0) as usize, len)
            }
        };
        if b.what != Behind::Itself {
            under.inpoint = 0.0;
            under.grade = Default::default();
            under.desqueeze = Default::default();
        }
        for i in 0..pieces {
            let mut u = under.clone();
            u.start = c.start + i as f64 * len;
            u.duration = len.min(c.end() - u.start);
            if u.duration < p.canvas.frame() / 2.0 {
                break;
            }
            let last = i + 1 == pieces;
            if i > 0 {
                u.fx.fade_in = 0.0;
            }
            if !last {
                u.fx.fade_out = 0.0;
            }
            // Loops shorter than a transition would jump; leave those plain.
            let come = coming.filter(|x| i == 0 && x.1 <= u.duration);
            let go = going.filter(|x| last && x.1 <= u.duration);
            self.add_clip(layer, t, &u, p, frame, 0.0, come, go)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn add_clip(
        &self,
        layer: &ges::Layer,
        t: TrackRef,
        c: &Clip,
        p: &Project,
        frame: Frame,
        vol: f64,
        coming: Option<(TransitionKind, f64)>,
        going: Option<(TransitionKind, f64)>,
    ) -> Result<(), String> {
        let picture_lane = matches!(t, TrackRef::Video | TrackRef::Overlay(_));
        match &c.kind {
            ClipKind::Media {
                path,
                has_video,
                has_audio,
                src_w,
                src_h,
                ..
            } => {
                let mut formats = ges::TrackType::empty();
                if *has_video && picture_lane && self.want_video {
                    formats |= ges::TrackType::VIDEO;
                }
                if *has_audio && !c.muted && vol > 0.0 && self.want_audio {
                    formats |= ges::TrackType::AUDIO;
                }
                if formats.is_empty() {
                    return Ok(());
                }
                let (mut src_w, mut src_h) = (*src_w, *src_h);
                let mut file = std::path::PathBuf::from(path);
                if formats.contains(ges::TrackType::VIDEO) {
                    if let Some((f, w, h)) = self.copies.get(path) {
                        (file, src_w, src_h) = (f.clone(), *w, *h);
                    }
                }
                let uri = crate::media::to_uri(&file);
                let clip = self.open(&uri)?;
                clip.set_supported_formats(formats);
                let speed = c.speed();
                let (start, length) = if formats.contains(ges::TrackType::VIDEO) {
                    let s = on_frame(c.start, self.fps);
                    let e = on_frame(c.end(), self.fps).max(s + gst::ClockTime::from_nseconds(1));
                    (s, e - s)
                } else {
                    (ns(c.start), ns(c.end()).saturating_sub(ns(c.start)))
                };
                // Moved onto a frame, it starts that much further into the file.
                clip.set_inpoint(ns(c.inpoint + (secs(start) - c.start) * speed));
                clip.set_start(start);
                // Shorter than either speed needs; the real length is set
                // once the speed effect is on (GES checks it against the file).
                clip.set_duration(if speed < 1.0 {
                    ns(secs(length) * speed)
                } else {
                    length
                });
                layer.add_clip(&clip).map_err(|e| e.to_string())?;
                // A hair past the file's end is allowed: the last picture
                // holds. Refused, the scene would stop short and flash black.
                if let Some(m) = clip.max_duration() {
                    clip.set_max_duration(Some(m + gst::ClockTime::from_mseconds(100)));
                }
                if speed != 1.0 {
                    if formats.contains(ges::TrackType::VIDEO) {
                        let fx = crate::speedelement::effect(speed)?;
                        clip.add(&fx).map_err(|e| e.to_string())?;
                        set_child(&fx, "speed", speed.to_value())?;
                    }
                    if formats.contains(ges::TrackType::AUDIO) {
                        let fx = ges::Effect::new("pitch")
                            .map_err(|_| "changing speed with sound needs the soundtouch plugin (gstreamer1-plugins-bad-free)".to_string())?;
                        clip.add(&fx).map_err(|e| e.to_string())?;
                        set_child(&fx, "tempo", (speed as f32).to_value())?;
                    }
                    // The file may be a hair shorter than its header says.
                    if !clip.set_duration(length) {
                        let limit = clip.duration_limit();
                        clip.set_duration(limit);
                    }
                }
                if formats.contains(ges::TrackType::VIDEO) {
                    self.picture(
                        clip.upcast_ref(),
                        c,
                        src_w,
                        src_h,
                        p,
                        frame,
                        t == TrackRef::Video,
                        coming,
                        going,
                    )?;
                }
                if formats.contains(ges::TrackType::AUDIO) {
                    self.sound(clip.upcast_ref(), c, vol, coming, going)?;
                }
            }
            ClipKind::Image { path, src_w, src_h } => {
                if !self.want_video {
                    return Ok(());
                }
                let uri = crate::media::to_uri(std::path::Path::new(path));
                let clip = self.open(&uri)?;
                clip.set_supported_formats(ges::TrackType::VIDEO);
                // Stills have no source time: inpoint must be 0.
                let s = on_frame(c.start, self.fps);
                clip.set_start(s);
                clip.set_duration(on_frame(c.end(), self.fps).saturating_sub(s));
                layer.add_clip(&clip).map_err(|e| e.to_string())?;
                // Pictures fit inside the frame (bars), unless told to fill.
                self.picture(
                    clip.upcast_ref(),
                    c,
                    *src_w,
                    *src_h,
                    p,
                    frame,
                    false,
                    coming,
                    going,
                )?;
            }
            ClipKind::Title(spec) => {
                if !self.want_video {
                    return Ok(());
                }
                let clip = ges::TitleClip::new().ok_or("GES title clips unavailable")?;
                let s = on_frame(c.start, self.fps);
                clip.set_start(s);
                clip.set_duration(on_frame(c.end(), self.fps).saturating_sub(s));
                layer.add_clip(&clip).map_err(|e| e.to_string())?;
                let h = frame.out_h;
                let _ = clip.set_child_property("text", plain(&spec.text).to_value());
                let _ = clip
                    .set_child_property("font-desc", spec.font_desc(frame.text_unit()).to_value());
                let _ = clip.set_child_property("color", spec.color.to_value());
                let _ = clip.set_child_property("foreground-color", spec.background.to_value());
                // Margins as shares of the frame, so the preview, a 720p and a
                // 4K export all look alike (padding would be in pixels).
                let el: &ges::TimelineElement = clip.upcast_ref();
                set_enum_child(el, "halignment", "position");
                let x = match spec.halign {
                    crate::titles::HAlign::Left => 0.05,
                    crate::titles::HAlign::Center => 0.5,
                    crate::titles::HAlign::Right => 0.95,
                };
                let _ = clip.set_child_property("xpos", x.to_value());
                set_enum_child(el, "valignment", "position");
                let y = if spec.kind == TitleKind::Credits {
                    0.0
                } else {
                    match spec.valign {
                        VAlign::Top => 0.08,
                        VAlign::Center => 0.5,
                        VAlign::Bottom => 0.9,
                    }
                };
                let _ = clip.set_child_property("ypos", y.to_value());
                if let Some(o) = overlay_of(clip.upcast_ref()) {
                    // On by default, it multiplies the size by width / 640.
                    o.set_property("auto-resize", false);
                    o.set_property_from_str(
                        "line-alignment",
                        match spec.halign {
                            crate::titles::HAlign::Left => "left",
                            crate::titles::HAlign::Center => "center",
                            crate::titles::HAlign::Right => "right",
                        },
                    );
                }
                if spec.boxed {
                    if let Some(o) = overlay_of(clip.upcast_ref()) {
                        o.set_property("shaded-background", true);
                    }
                }
                let tall = h as f64 / frame.text_unit().max(1) as f64;
                self.animate_title(clip.upcast_ref(), spec, c.duration, h, tall)?;
                self.picture(
                    clip.upcast_ref(),
                    c,
                    p.canvas.width,
                    p.canvas.height,
                    p,
                    frame,
                    true,
                    coming,
                    going,
                )?;
            }
        }
        Ok(())
    }

    /// Crop, placement, movement, opacity, colour and effects of a picture.
    #[allow(clippy::too_many_arguments)]
    fn picture(
        &self,
        clip: &ges::Clip,
        c: &Clip,
        src_w: u32,
        src_h: u32,
        p: &Project,
        f: Frame,
        fill: bool,
        coming: Option<(TransitionKind, f64)>,
        going: Option<(TransitionKind, f64)>,
    ) -> Result<(), String> {
        let title = c.is_title();
        let (cw, ch) = (p.canvas.width, p.canvas.height);
        let known = src_w > 0 && src_h > 0;
        let lay = crate::fx::layout(
            &c.fx,
            &c.desqueeze,
            src_w.max(2),
            src_h.max(2),
            cw,
            ch,
            fill,
        );

        // One effect bin, in order: crop, turn, colour + green screen, effects.
        let mut parts: Vec<String> = Vec::new();
        if lay.crops() && known {
            // drop-allocation: libav decodes straight into downstream memory,
            // and aborts if a crop has made that memory a different size.
            parts.push(format!(
                "identity drop-allocation=true ! videocrop left={} top={} right={} bottom={}",
                lay.crop_l, lay.crop_t, lay.crop_r, lay.crop_b
            ));
        }
        match c.fx.rotate {
            90 => parts.push("videoflip video-direction=90r".into()),
            180 => parts.push("videoflip video-direction=180".into()),
            270 => parts.push("videoflip video-direction=90l".into()),
            _ => {}
        }
        if c.fx.flip_h {
            parts.push("videoflip video-direction=horiz".into());
        }
        if c.fx.flip_v {
            parts.push("videoflip video-direction=vert".into());
        }
        let graded = !c.grade.is_neutral();
        if graded {
            parts.push(crate::gstplugin::grade_bin(self.gpu_grade).into());
        }
        let spatial = crate::fx::Spatial {
            t0: c.inpoint,
            ..c.fx.spatial
        };
        if spatial.is_active() {
            parts.push("videoconvert ! video/x-raw,format=RGBA ! phosphorfx".into());
        }
        if !parts.is_empty() {
            let fx = ges::Effect::new("phosphorlook").map_err(|e| e.to_string())?;
            clip.add(&fx).map_err(|e| e.to_string())?;
            set_child(&fx, "chain", parts.join(" ! ").to_value())?;
            if graded {
                set_child(
                    &fx,
                    "params",
                    serde_json::to_string(&c.grade)
                        .unwrap_or_default()
                        .to_value(),
                )?;
            }
            if spatial.is_active() {
                set_child(
                    &fx,
                    "spatial",
                    serde_json::to_string(&spatial)
                        .unwrap_or_default()
                        .to_value(),
                )?;
            }
        }

        let d = c.duration;
        // Movement: the clip's own, times what its transitions do.
        type Move = (f64, f64, f64);
        let own = c.fx.motion.keyframes(d);
        let own_at = |t: f64| -> Move {
            if own.is_empty() {
                return (1.0, 0.0, 0.0);
            }
            let i = own.partition_point(|k| k.0 <= t);
            let a = own[i.saturating_sub(1)];
            let b = own[i.min(own.len() - 1)];
            let u = if b.0 > a.0 {
                ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (
                a.1 + (b.1 - a.1) * u,
                a.2 + (b.2 - a.2) * u,
                a.3 + (b.3 - a.3) * u,
            )
        };
        let join_at = |t: f64| -> Move {
            let (mut z, mut x, mut y) = (1.0, 0.0, 0.0);
            if let Some((k, len)) = coming {
                let left = 1.0 - (t / len).clamp(0.0, 1.0);
                match k {
                    TransitionKind::SlideLeft | TransitionKind::Push => x += left,
                    TransitionKind::SlideUp => y += left,
                    TransitionKind::Zoom => z *= 1.0 - 0.7 * left,
                    _ => {}
                }
            }
            if let Some((TransitionKind::Push, len)) = going {
                x -= ((t - (d - len)) / len).clamp(0.0, 1.0);
            }
            (z, x, y)
        };
        let moves = |k: TransitionKind| {
            matches!(
                k,
                TransitionKind::SlideLeft
                    | TransitionKind::SlideUp
                    | TransitionKind::Push
                    | TransitionKind::Zoom
            )
        };
        let mut times: Vec<f64> = own.iter().map(|k| k.0).collect();
        if let Some((k, len)) = coming.filter(|c| moves(c.0)) {
            let _ = k;
            times.extend([0.0, len]);
        }
        if let Some((_, len)) = going.filter(|g| g.0 == TransitionKind::Push) {
            times.extend([0.0, d - len, d]);
        }
        let rect = |t: f64| {
            let (a, b) = (own_at(t), join_at(t));
            let (x, y, w, h) = lay.moved(a.0 * b.0, a.1 + b.1, a.2 + b.2, cw as f64, ch as f64);
            [
                (x * f.sx + f.off_x).round(),
                (y * f.sy + f.off_y).round(),
                (w * f.sx).round().max(1.0),
                (h * f.sy).round().max(1.0),
            ]
        };
        const NAMES: [&str; 4] = ["posx", "posy", "width", "height"];
        let plain_title = title && c.fx.zoom == 1.0 && c.fx.pos == [0.0; 2];
        if known && !(plain_title && times.is_empty()) {
            let r = rect(0.0);
            for (n, v) in NAMES.iter().zip(r) {
                let _ = clip.set_child_property(n, (v as i32).to_value());
            }
        }
        // Keyframes run on the footage's own clock: they start where the
        // clip starts in the file and go at the clip's speed.
        let clock = |t: f64| {
            let base = if matches!(c.kind, ClipKind::Media { .. }) {
                c.inpoint
            } else {
                0.0
            };
            ns(base + t * c.speed())
        };
        let source =
            clip.find_track_element(Some(&self.video_track), ges::VideoSource::static_type());
        if !times.is_empty() && known {
            // Pin both ends: GES carries on past the last keyframe otherwise.
            times.extend([0.0, d]);
            times.sort_by(|a, b| a.total_cmp(b));
            times.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
            let source = source.as_ref().ok_or("no picture to move")?;
            for (i, n) in NAMES.iter().enumerate() {
                let keys: Vec<_> = times.iter().map(|&t| (clock(t), rect(t)[i])).collect();
                bind(source, n, &keys)?;
            }
        }

        let mut ramps = crate::fx::fade_ramps(d, c.fx.fade_in, c.fx.fade_out);
        match coming {
            Some((TransitionKind::Crossfade | TransitionKind::Zoom, len)) => ramps.push(Ramp {
                t0: 0.0,
                t1: len,
                v0: 0.0,
                v1: 1.0,
            }),
            Some((TransitionKind::DipBlack, len)) => ramps.push(Ramp {
                t0: len / 2.0,
                t1: len,
                v0: 0.0,
                v1: 1.0,
            }),
            _ => {}
        }
        if let Some((TransitionKind::DipBlack, len)) = going {
            ramps.push(Ramp {
                t0: d - len,
                t1: d - len / 2.0,
                v0: 1.0,
                v1: 0.0,
            });
        }
        let env = crate::fx::envelope(d, c.fx.opacity.clamp(0.0, 1.0), &ramps);
        if env.len() > 1 {
            let keys: Vec<_> = env.iter().map(|&(t, v)| (clock(t), v)).collect();
            bind(source.as_ref().ok_or("no picture to fade")?, "alpha", &keys)?;
        } else if env[0].1 < 1.0 {
            let _ = clip.set_child_property("alpha", env[0].1.to_value());
        }
        Ok(())
    }

    fn sound(
        &self,
        clip: &ges::Clip,
        c: &Clip,
        vol: f64,
        coming: Option<(TransitionKind, f64)>,
        going: Option<(TransitionKind, f64)>,
    ) -> Result<(), String> {
        if c.fx.remove_voice {
            let fx = ges::Effect::new(
                "audioconvert ! audio/x-raw,channels=2 ! audiokaraoke ! audioconvert",
            )
            .map_err(|e| e.to_string())?;
            clip.add(&fx).map_err(|e| e.to_string())?;
        }
        let d = c.duration;
        let mut ramps = crate::fx::fade_ramps(d, c.fx.sound_fade_in, c.fx.sound_fade_out);
        if let Some((_, len)) = coming {
            ramps.push(Ramp {
                t0: 0.0,
                t1: len,
                v0: 0.0,
                v1: 1.0,
            });
        }
        if let Some((_, len)) = going {
            ramps.push(Ramp {
                t0: d - len,
                t1: d,
                v0: 1.0,
                v1: 0.0,
            });
        }
        let env = crate::fx::envelope(d, vol, &ramps);
        if env.len() == 1 {
            let _ = clip.set_child_property("volume", vol.to_value());
            return Ok(());
        }
        let source = clip
            .find_track_element(Some(&self.audio_track), ges::AudioSource::static_type())
            .ok_or("no sound to fade")?;
        let keys: Vec<_> = env
            .iter()
            .map(|&(t, v)| (ns(c.inpoint + t * c.speed()), v))
            .collect();
        bind(&source, "volume", &keys)
    }

    fn animate_title(
        &self,
        clip: &ges::Clip,
        spec: &crate::titles::TitleSpec,
        dur: f64,
        h: u32,
        tall: f64,
    ) -> Result<(), String> {
        let k = spec.keyframes(dur, tall);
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

    /// The export is complete: give the file its real name.
    pub fn finish(&self) -> Result<(), String> {
        self.stop();
        match &self.target {
            Some((part, out)) => std::fs::rename(part, out)
                .map_err(|e| format!("the film was made but couldn't be renamed: {e}")),
            None => Ok(()),
        }
    }

    /// The export failed or was cancelled: leave nothing behind.
    pub fn discard(&self) {
        self.stop();
        if let Some((part, _)) = &self.target {
            let _ = std::fs::remove_file(part);
        }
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

fn set_child(fx: &ges::Effect, name: &str, v: gst::glib::Value) -> Result<(), String> {
    ges::prelude::TimelineElementExtManual::set_child_property(fx, name, v)
        .map_err(|e| format!("{name}: {e}"))
}

/// Keyframe a source's property with real (not 0..1) values.
fn bind(
    source: &ges::TrackElement,
    prop: &str,
    keys: &[(gst::ClockTime, f64)],
) -> Result<(), String> {
    let cs = gst_controller::InterpolationControlSource::new();
    cs.set_mode(gst_controller::InterpolationMode::Linear);
    for (t, v) in keys {
        cs.set(*t, *v);
    }
    if source.set_control_source(&cs, prop, "direct-absolute") {
        Ok(())
    } else {
        Err(format!("{prop} can't be animated"))
    }
}

/// GStreamer reads titles as Pango markup; people type "Tom & Jerry <3".
fn plain(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The text element inside a title clip.
fn overlay_of(clip: &ges::Clip) -> Option<gst::Element> {
    let source = clip.find_track_element(None::<&ges::Track>, ges::TitleSource::static_type())?;
    let (o, _) = ges::prelude::TimelineElementExt::lookup_child(&source, "text")?;
    o.downcast::<gst::Element>().ok()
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
    let set = |k: &str, v: &str| crate::codecs::set_option(el, k, v);
    let gop = "48";
    // Every key frame a full one (IDR). Left alone, x264 and x265 answer
    // two cuts close together with an I-frame that later pictures reach
    // back across; the file's index then lists it as a place to jump to,
    // and a player that does shows grey rubbish.
    let clean = "min-keyint=1";
    if name == plan.video_factory.as_str() {
        match (name.as_str(), plan.video_kbps, plan.constant_quality) {
            ("nvh264enc" | "nvh265enc", Some(k), _) => {
                set("rc-mode", "vbr");
                set("bitrate", &k.to_string());
                // A Blu-ray player allows no peaks above the disc's limit.
                let peak = if plan.extension == "m2ts" {
                    k
                } else {
                    k * 3 / 2
                };
                set("max-bitrate", &peak.to_string());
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
                        &format!("{clean}:bluray-compat=1:level=4.1:vbv-maxrate=40000:vbv-bufsize=30000:slices=4"),
                    );
                } else {
                    set("option-string", clean);
                }
            }
            ("x264enc", None, Some(q)) => {
                set("pass", "quant");
                set("quantizer", &q.to_string());
                set("speed-preset", "slow");
                set("key-int-max", gop);
                set("option-string", clean);
            }
            ("x265enc", Some(k), _) => {
                set("bitrate", &k.to_string());
                set("key-int-max", gop);
                set("option-string", &format!("{clean}:open-gop=0"));
                set("speed-preset", "slow");
            }
            ("x265enc", None, Some(q)) => {
                set("key-int-max", gop);
                set("option-string", &format!("crf={q}:{clean}:open-gop=0"));
                set("speed-preset", "slow");
            }
            ("vah264enc" | "vah265enc", Some(k), _) => {
                // Its ceiling is bitrate / target-percentage.
                let (k, share) = if plan.extension == "m2ts" {
                    (k * 9 / 10, 90)
                } else {
                    (k, 66)
                };
                set("rate-control", "vbr");
                set("target-percentage", &share.to_string());
                set("bitrate", &k.to_string());
                set("key-int-max", gop);
            }
            ("vah264enc" | "vah265enc", None, Some(q)) => {
                // One for each kind of frame; left alone, all but the key
                // frames stay at 26.
                set("rate-control", "cqp");
                for k in ["qpi", "qpp", "qpb"] {
                    set(k, &q.to_string());
                }
                set("key-int-max", gop);
            }
            _ => {}
        }
    } else if name == "lamemp3enc" {
        set("target", "bitrate");
        set("cbr", "true");
        set("bitrate", &plan.audio_kbps.to_string());
    } else if name == "mp4mux" {
        // Index first, so a browser can start before it has the whole file.
        set("faststart", "true");
    } else if name == plan.audio_factory.as_str() && plan.audio_kbps > 0 {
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

/// What the encoder's output must be. x264 makes exactly the H.264 profile
/// and level it's asked for. Graphics cards choose a variant of "high" and
/// the level themselves, and label the file with it; asking for one exact
/// label makes them fail with "not-negotiated". Every player that plays
/// "high" plays these.
pub fn asked_caps(plan: &Plan) -> String {
    if plan.codec != crate::export::Codec::H264 || plan.video_factory == "x264enc" {
        return plan.video_caps.clone();
    }
    plan.video_caps
        .replace(
            "profile=high",
            "profile=(string){high,progressive-high,constrained-high}",
        )
        .replace(",level=(string)4.1", "")
}

/// The picture a graphics card encoder is fed. Left to choose, NVENC takes
/// the timeline's picture with its transparency, converts the colours itself
/// and labels the result BT.709. GES fixes that label after the first frame,
/// GStreamer then wants the same label on the way in, and the export stops
/// with "not-negotiated".
pub fn fed_caps(plan: &Plan) -> Option<&'static str> {
    if !crate::export::is_gpu_encoder(&plan.video_factory) {
        return None;
    }
    Some(match plan.codec {
        crate::export::Codec::Hevc10 => "video/x-raw,format=P010_10LE",
        _ => "video/x-raw,format=NV12",
    })
}

/// Encode a second for real, the way an export does.
pub fn try_encoder(factory: &str, all: &[String]) -> Result<(), String> {
    use crate::export;
    let hevc = export::HEVC_FACTORIES.contains(&factory);
    let have: Vec<String> = all
        .iter()
        .filter(|a| {
            *a == factory
                || !(export::H264_FACTORIES.contains(&a.as_str())
                    || export::HEVC_FACTORIES.contains(&a.as_str()))
        })
        .cloned()
        .collect();
    try_plan(&export::plan(
        export::Preset::Jellyfin { hevc },
        1.0,
        640,
        360,
        &have,
    )?)
}

/// See [`try_encoder`].
pub fn try_plan(plan: &Plan) -> Result<(), String> {
    let pipe = gst::Pipeline::new();
    pipe.connect_deep_element_added({
        let plan = plan.clone();
        move |_, _, el| prepare_element(el, &plan)
    });
    let e = |e: &dyn std::fmt::Display| e.to_string();
    let src = gst::parse::bin_from_description_with_name(
        "videotestsrc num-buffers=24 ! capsfilter caps=\"video/x-raw,format=AYUV,width=640,height=360,framerate=24/1,colorimetry=bt601\"",
        true,
        "trial",
    )
    .map_err(|x| e(&x))?;
    let enc = gst::ElementFactory::make("encodebin")
        .property("profile", encoding_profile(plan))
        // One picture at a time. A refusal travels back to the source, and
        // one that has already sent everything never hears of it.
        .property("queue-buffers-max", 1u32)
        .build()
        .map_err(|x| e(&x))?;
    let sink = gst::ElementFactory::make("fakesink")
        .property("sync", false)
        .build()
        .map_err(|x| e(&x))?;
    pipe.add_many([src.upcast_ref(), &enc, &sink])
        .map_err(|x| e(&x))?;
    let pad = enc
        .request_pad_simple("video_%u")
        .ok_or("the encoder doesn't fit the export")?;
    src.static_pad("src")
        .ok_or("no source")?
        .link(&pad)
        .map_err(|x| e(&x))?;
    enc.link(&sink).map_err(|x| e(&x))?;
    let mut result = pipe
        .set_state(gst::State::Playing)
        .map(|_| ())
        .map_err(|x| e(&x));
    if let Some(bus) = pipe.bus() {
        // The first error says why; a refused start leaves it here too.
        match bus.timed_pop_filtered(
            gst::ClockTime::from_seconds(10),
            &[gst::MessageType::Error, gst::MessageType::Eos],
        ) {
            Some(m) => {
                if let gst::MessageView::Error(x) = m.view() {
                    result = Err(format!("{} ({})", x.error(), x.debug().unwrap_or_default()));
                }
            }
            None => result = result.and(Err("no answer in 10 seconds".into())),
        }
    }
    let _ = pipe.set_state(gst::State::Null);
    result
}

pub fn encoding_profile(plan: &Plan) -> gst_pbutils::EncodingProfile {
    let caps = |s: &str| gst::Caps::from_str(s).unwrap_or_else(|_| gst::Caps::new_any());
    let acaps = caps(&plan.audio_caps);
    let mut ab = gst_pbutils::EncodingAudioProfile::builder(&acaps).presence(0);
    if !plan.audio_factory.is_empty() {
        ab = ab.preset_name(&plan.audio_factory);
    }
    let audio = ab.build();
    if plan.is_sound_only() {
        if plan.container_caps.is_empty() {
            return audio.upcast();
        }
        return gst_pbutils::EncodingContainerProfile::builder(&caps(&plan.container_caps))
            .name("phosphor-film")
            .add_profile(audio)
            .build()
            .upcast();
    }
    let asked = caps(&asked_caps(plan));
    let fed = fed_caps(plan).map(caps);
    let mut video = gst_pbutils::EncodingVideoProfile::builder(&asked)
        .preset_name(&plan.video_factory)
        .presence(0)
        // The timeline already runs at the film's frame rate. Encodebin's
        // own videorate holds a frame back and loses it when the picture's
        // format changes between clips: a cut one frame early.
        .variable_framerate(true)
        // GES sets these two on every export; the encoder trial needs them
        // as well, or it passes what an export then fails.
        .single_segment(true)
        .allow_dynamic_output(false);
    if let Some(fed) = &fed {
        video = video.restriction(fed);
    }
    let video = video.build();
    gst_pbutils::EncodingContainerProfile::builder(&caps(&plan.container_caps))
        .name("phosphor-film")
        .add_profile(video)
        .add_profile(audio)
        .build()
        .upcast()
}

/// Frames go straight from the compositor into the GIF encoder.
fn gif_sink(out: &std::path::Path, fps: (i32, i32)) -> Result<gst::Element, String> {
    let bin = gst::parse::bin_from_description(
        "videoconvert ! video/x-raw,format=RGBA ! appsink name=gif sync=false max-buffers=2",
        true,
    )
    .map_err(|e| e.to_string())?;
    let sink = bin
        .by_name("gif")
        .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
        .ok_or("no GIF sink")?;
    let file = std::fs::File::create(out).map_err(|e| e.to_string())?;
    let mut file = Some(std::io::BufWriter::new(file));
    let mut enc: Option<gif::Encoder<std::io::BufWriter<std::fs::File>>> = None;
    let delay = (100.0 * fps.1 as f64 / fps.0 as f64).round().max(2.0) as u16;
    let mut last: Option<gst::ClockTime> = None;
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |s| {
                let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let buf = sample.buffer().ok_or(gst::FlowError::Error)?;
                if last.is_some() && buf.pts() <= last {
                    return Ok(gst::FlowSuccess::Ok);
                }
                last = buf.pts();
                let info = sample
                    .caps()
                    .and_then(|c| gst_video::VideoInfo::from_caps(c).ok())
                    .ok_or(gst::FlowError::NotNegotiated)?;
                let (w, h) = (info.width() as usize, info.height() as usize);
                let map = buf.map_readable().map_err(|_| gst::FlowError::Error)?;
                let mut px = Vec::with_capacity(w * h * 4);
                let stride = info.stride()[0] as usize;
                for y in 0..h {
                    px.extend_from_slice(&map[y * stride..y * stride + w * 4]);
                }
                // GIF transparency is all-or-nothing; a film frame is solid.
                px.chunks_mut(4).for_each(|p| p[3] = 255);
                if enc.is_none() {
                    let f = file.take().ok_or(gst::FlowError::Error)?;
                    let mut e = gif::Encoder::new(f, w as u16, h as u16, &[])
                        .map_err(|_| gst::FlowError::Error)?;
                    e.set_repeat(gif::Repeat::Infinite)
                        .map_err(|_| gst::FlowError::Error)?;
                    enc = Some(e);
                }
                let mut f = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut px, 10);
                f.delay = delay;
                enc.as_mut()
                    .ok_or(gst::FlowError::Error)?
                    .write_frame(&f)
                    .map_err(|_| gst::FlowError::Error)?;
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
    Ok(bin.upcast())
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
    // Always from the original files.
    render_using(p, plan, out_path, gpu_grade, Default::default())
}

fn render_using(
    p: &Project,
    plan: &Plan,
    out_path: &std::path::Path,
    gpu_grade: bool,
    copies: std::collections::HashMap<String, (std::path::PathBuf, u32, u32)>,
) -> Result<Engine, String> {
    // encodebin only considers encoders with a rank; some good ones (e.g.
    // avenc_aac, avenc_ac3) have none, so rank the chosen pair for this run.
    for f in [&plan.video_factory, &plan.audio_factory]
        .into_iter()
        .filter(|f| !f.is_empty())
    {
        if let Some(fac) = gst::ElementFactory::find(f) {
            if fac.rank() < gst::Rank::PRIMARY {
                fac.set_rank(gst::Rank::PRIMARY);
            }
        }
    }
    crate::export::check_target(p, out_path)?;
    let part = crate::export::part_path(out_path);
    let mut eng = Engine::with_tracks(gpu_grade, !plan.is_sound_only(), !plan.is_gif())?;
    let (fps_num, fps_den) = plan.fps.unwrap_or((p.canvas.fps_num, p.canvas.fps_den));
    eng.set_output_par(
        plan.width,
        plan.height,
        fps_num,
        fps_den,
        plan.pixel_aspect.unwrap_or(1.0),
    );
    eng.copies = copies;
    eng.rebuild(p)?;
    if !eng.skipped.is_empty() {
        // A preview may limp along; a finished film may not lose a clip.
        return Err(format!(
            "couldn't use {}. Is the file still there, and does Codecs show its format?",
            eng.skipped.join(", ")
        ));
    }
    eng.target = Some((part.clone(), out_path.to_path_buf()));
    if plan.is_gif() {
        let sink = gif_sink(&part, (fps_num, fps_den))?;
        eng.pipeline.set_property("video-sink", &sink);
        eng.pipeline
            .set_mode(ges::PipelineFlags::VIDEO_PREVIEW)
            .map_err(|e| format!("couldn't switch to export: {e}"))?;
        return Ok(eng);
    }
    // Hook encoder set-up BEFORE the render settings: GES builds encodebin
    // (encoder, muxer) while applying them, so a hook connected afterwards
    // never sees them (0.1.0 bug: bitrates were silently left at defaults).
    let plan2 = plan.clone();
    eng.pipeline
        .connect_deep_element_added(move |_, _, el| prepare_element(el, &plan2));
    let uri = crate::media::to_uri(&part);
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

/// The finished picture at `t`, effects and all, as a small JPEG (for the
/// assistant). Never on the GUI thread.
pub fn frame_jpeg(p: &Project, t: f64, max_w: u32) -> Result<Vec<u8>, String> {
    let mut eng = Engine::with_tracks(false, true, false)?;
    let (w, h) = crate::desqueeze::fit_within(
        p.canvas.width,
        p.canvas.height,
        max_w.max(16),
        max_w.max(16),
    );
    eng.set_output(w, h, p.canvas.fps_num, p.canvas.fps_den);
    eng.rebuild(p)?;
    let bin = gst::parse::bin_from_description(
        "videoconvert ! jpegenc quality=88 ! appsink name=out sync=false max-buffers=1",
        true,
    )
    .map_err(|e| e.to_string())?;
    let sink = bin
        .by_name("out")
        .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
        .ok_or("no sink")?;
    eng.pipeline.set_property("video-sink", &bin);
    let r = (|| {
        eng.pipeline
            .set_mode(ges::PipelineFlags::VIDEO_PREVIEW)
            .map_err(|e| e.to_string())?;
        eng.pipeline
            .set_state(gst::State::Paused)
            .map_err(|_| "the film can't be shown".to_string())?;
        let wait = gst::ClockTime::from_seconds(20);
        eng.pipeline
            .state(wait)
            .0
            .map_err(|_| "the film can't be shown".to_string())?;
        // The very last instant has no frame of its own.
        let last = (p.duration() - p.canvas.frame() * 1.5).max(0.0);
        eng.seek(t.clamp(0.0, last), true);
        eng.pipeline
            .state(wait)
            .0
            .map_err(|_| "couldn't go to that moment".to_string())?;
        let s = sink.try_pull_preroll(wait).ok_or("no picture there")?;
        let b = s.buffer().ok_or("no picture there")?;
        let jpg = b.map_readable().map_err(|e| e.to_string())?.to_vec();
        Ok(jpg)
    })();
    eng.stop();
    r
}

/// Run an export to completion on the current thread (used by `--export`
/// and the tests). The GUI drives `render` from its main loop instead.
pub fn render_blocking(
    p: &Project,
    plan: &Plan,
    out_path: &std::path::Path,
    gpu_grade: bool,
    progress: impl FnMut(f64),
) -> Result<(), String> {
    render_blocking_using(p, plan, out_path, gpu_grade, Default::default(), progress)
}

/// As `render_blocking`, but reading smooth copies in place of the files
/// they stand for. The app never exports this way; the tests use it to see
/// what the viewer shows.
#[doc(hidden)]
pub fn render_blocking_using(
    p: &Project,
    plan: &Plan,
    out_path: &std::path::Path,
    gpu_grade: bool,
    copies: std::collections::HashMap<String, (std::path::PathBuf, u32, u32)>,
    mut progress: impl FnMut(f64),
) -> Result<(), String> {
    let eng = render_using(p, plan, out_path, gpu_grade, copies)?;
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
                    eng.discard();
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
    eng.finish()?;
    progress(1.0);
    Ok(())
}
