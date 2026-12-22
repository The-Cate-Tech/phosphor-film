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

use crate::export::Plan;
use crate::fx::{Ramp, TransitionKind};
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
    out_w: u32,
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
            audio_track,
            skipped: Vec::new(),
            want_video: true,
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
            let layers: Vec<ges::Layer> = (0..=top)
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
                if let Err(e) =
                    self.add_clip(&layers[top - depth[i]], t, c, p, frame, vol, coming, going)
                {
                    // One unreadable file shouldn't stop the rest from playing.
                    eprintln!("phosphor-film: skipped clip {} ({}): {e}", c.id, c.name());
                    self.skipped.push(c.name());
                }
            }
        }
        self.timeline.commit();
        Ok(())
    }

    /// Burned-in captions: one see-through title per caption, above all else.
    fn add_captions(&mut self, p: &Project, frame: Frame) {
        let st = &p.caption_style;
        if !st.burn_in || p.captions.is_empty() {
            return;
        }
        let layer = self.timeline.append_layer();
        layer.set_auto_transition(false);
        let px = (st.size.clamp(0.02, 0.2) * frame.out_h as f64)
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
            clip.set_start(ns(start));
            clip.set_duration(ns(end) - ns(start));
            if layer.add_clip(&clip).is_err() {
                continue;
            }
            let text = crate::captions::wrap(&c.text, chars.max(12));
            let _ = clip.set_child_property("text", plain(&text).to_value());
            let _ = clip.set_child_property(
                "font-desc",
                format!("{} Bold {px}", st.font_family).to_value(),
            );
            let _ = clip.set_child_property("color", st.color.to_value());
            let _ = clip.set_child_property("foreground-color", 0u32.to_value());
            let el: &ges::TimelineElement = clip.upcast_ref();
            set_enum_child(el, "halignment", "center");
            set_enum_child(el, "valignment", "position");
            let _ = clip.set_child_property("ypos", st.position.clamp(0.0, 1.0).to_value());
            if let Some(o) = overlay_of(clip.upcast_ref()) {
                o.set_property("shaded-background", st.boxed);
                o.set_property_from_str("line-alignment", "center");
            }
        }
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
                if *has_audio && !c.muted && vol > 0.0 {
                    formats |= ges::TrackType::AUDIO;
                }
                if formats.is_empty() {
                    return Ok(());
                }
                let uri = crate::media::to_uri(std::path::Path::new(path));
                let clip = ges::UriClip::new(&uri).map_err(|e| e.to_string())?;
                clip.set_supported_formats(formats);
                let speed = c.speed();
                clip.set_inpoint(ns(c.inpoint));
                clip.set_start(ns(c.start));
                // Shorter than either speed needs; the real length is set
                // once the speed effect is on (GES checks it against the file).
                clip.set_duration(ns(if speed == 1.0 {
                    c.duration
                } else {
                    c.duration.min(c.duration * speed)
                }));
                layer.add_clip(&clip).map_err(|e| e.to_string())?;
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
                    if !clip.set_duration(ns(c.duration)) {
                        let limit = clip.duration_limit();
                        clip.set_duration(limit);
                    }
                }
                if formats.contains(ges::TrackType::VIDEO) {
                    self.picture(
                        clip.upcast_ref(),
                        c,
                        *src_w,
                        *src_h,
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
                let clip = ges::UriClip::new(&uri).map_err(|e| e.to_string())?;
                clip.set_supported_formats(ges::TrackType::VIDEO);
                // Stills have no source time: inpoint must be 0.
                clip.set_start(ns(c.start));
                clip.set_duration(ns(c.duration));
                layer.add_clip(&clip).map_err(|e| e.to_string())?;
                // Pictures fit inside the frame (bars), they aren't cropped.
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
                clip.set_start(ns(c.start));
                clip.set_duration(ns(c.duration));
                layer.add_clip(&clip).map_err(|e| e.to_string())?;
                let h = frame.out_h;
                let _ = clip.set_child_property("text", plain(&spec.text).to_value());
                let _ = clip.set_child_property("font-desc", spec.font_desc(h).to_value());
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
            let fx = ges::Effect::new(&parts.join(" ! ")).map_err(|e| e.to_string())?;
            clip.add(&fx).map_err(|e| e.to_string())?;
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
