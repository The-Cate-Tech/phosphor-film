// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! `phosphorspeed`: plays the picture faster or slower by rescaling time
//! stamps, nothing else.
//!
//! Why not GStreamer's `videorate rate=`? It misplaces its output whenever a
//! clip starts partway into its file (its segment and its buffers are
//! rescaled from different origins), so slow motion on a trimmed clip showed
//! the wrong frames and ended early. Checked on GStreamer 1.24 and 1.26;
//! tests/look.rs `speed_changes_length_picture_and_sound` guards it.

use gst::glib;
use gst_base::prelude::*;
use std::sync::Mutex;

mod imp {
    use super::*;
    use gst_base::subclass::prelude::*;

    pub struct Speed {
        pub rate: Mutex<f64>,
    }

    impl Default for Speed {
        fn default() -> Self {
            Speed {
                rate: Mutex::new(1.0),
            }
        }
    }

    impl Speed {
        fn rate(&self) -> f64 {
            *self.rate.lock().unwrap()
        }
    }

    fn scale(t: Option<gst::ClockTime>, by: f64) -> Option<gst::ClockTime> {
        t.map(|t| gst::ClockTime::from_nseconds((t.nseconds() as f64 * by).round() as u64))
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Speed {
        const NAME: &'static str = "PhosphorFilmSpeed";
        type Type = super::Speed;
        type ParentType = gst_base::BaseTransform;
    }

    impl ObjectImpl for Speed {
        fn properties() -> &'static [glib::ParamSpec] {
            static P: std::sync::OnceLock<Vec<glib::ParamSpec>> = std::sync::OnceLock::new();
            P.get_or_init(|| {
                vec![glib::ParamSpecDouble::builder("speed")
                    .nick("Speed")
                    .blurb("1 = normal, 0.5 = half speed")
                    .minimum(0.01)
                    .maximum(100.0)
                    .default_value(1.0)
                    .build()]
            })
        }
        fn set_property(&self, _id: usize, value: &glib::Value, _p: &glib::ParamSpec) {
            if let Ok(v) = value.get::<f64>() {
                *self.rate.lock().unwrap() = v;
            }
        }
        fn property(&self, _id: usize, _p: &glib::ParamSpec) -> glib::Value {
            self.rate().to_value()
        }
    }

    impl GstObjectImpl for Speed {}

    impl ElementImpl for Speed {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static M: std::sync::OnceLock<gst::subclass::ElementMetadata> =
                std::sync::OnceLock::new();
            Some(M.get_or_init(|| {
                gst::subclass::ElementMetadata::new(
                    "Phosphor Film speed",
                    "Filter/Effect/Video",
                    "Slow motion and fast forward by rescaling time stamps",
                    "Dennis Walter Godowsky",
                )
            }))
        }
        fn pad_templates() -> &'static [gst::PadTemplate] {
            static T: std::sync::OnceLock<Vec<gst::PadTemplate>> = std::sync::OnceLock::new();
            T.get_or_init(|| {
                let caps = gst::Caps::builder("video/x-raw").any_features().build();
                [
                    ("src", gst::PadDirection::Src),
                    ("sink", gst::PadDirection::Sink),
                ]
                .map(|(n, d)| gst::PadTemplate::new(n, d, gst::PadPresence::Always, &caps).unwrap())
                .to_vec()
            })
        }
    }

    impl BaseTransformImpl for Speed {
        const MODE: gst_base::subclass::BaseTransformMode =
            gst_base::subclass::BaseTransformMode::AlwaysInPlace;
        const PASSTHROUGH_ON_SAME_CAPS: bool = false;
        const TRANSFORM_IP_ON_PASSTHROUGH: bool = false;

        fn transform_ip(
            &self,
            buf: &mut gst::BufferRef,
        ) -> Result<gst::FlowSuccess, gst::FlowError> {
            let by = 1.0 / self.rate();
            let (pts, dts, dur) = (
                scale(buf.pts(), by),
                scale(buf.dts(), by),
                scale(buf.duration(), by),
            );
            buf.set_pts(pts);
            buf.set_dts(dts);
            buf.set_duration(dur);
            Ok(gst::FlowSuccess::Ok)
        }

        fn sink_event(&self, event: gst::Event) -> bool {
            if let gst::EventView::Segment(s) = event.view() {
                if let Some(seg) = s.segment().downcast_ref::<gst::ClockTime>() {
                    let by = 1.0 / self.rate();
                    let mut out = seg.clone();
                    out.set_start(scale(seg.start(), by));
                    out.set_stop(scale(seg.stop(), by));
                    out.set_time(scale(seg.time(), by));
                    out.set_position(scale(seg.position(), by));
                    let ev = gst::event::Segment::builder(&out)
                        .seqnum(event.seqnum())
                        .build();
                    return self.parent_sink_event(ev);
                }
            }
            self.parent_sink_event(event)
        }

        fn src_event(&self, event: gst::Event) -> bool {
            if let gst::EventView::Seek(s) = event.view() {
                let (rate, flags, st, start, et, stop) = s.get();
                let by = self.rate();
                let conv = |v: gst::GenericFormattedValue| match v {
                    gst::GenericFormattedValue::Time(t) => scale(t, by),
                    _ => None,
                };
                if matches!(start, gst::GenericFormattedValue::Time(_)) {
                    let ev =
                        gst::event::Seek::builder(rate, flags, st, conv(start), et, conv(stop))
                            .seqnum(event.seqnum())
                            .build();
                    return self.parent_src_event(ev);
                }
            }
            self.parent_src_event(event)
        }
    }
}

glib::wrapper! {
    pub struct Speed(ObjectSubclass<imp::Speed>) @extends gst_base::BaseTransform, gst::Element, gst::Object;
}

/// A GES effect playing the picture at `speed`, with GES told how it bends
/// time (the bindings don't cover that call, hence the C function).
pub fn effect(speed: f64) -> Result<ges::Effect, String> {
    use ges::prelude::*;
    use std::ffi::c_void;
    unsafe extern "C" fn to_sink(
        _e: *mut ges::ffi::GESBaseEffect,
        t: gst::ffi::GstClockTime,
        _v: *mut glib::ffi::GHashTable,
        d: glib::ffi::gpointer,
    ) -> gst::ffi::GstClockTime {
        (t as f64 * *(d as *const f64)) as u64
    }
    unsafe extern "C" fn to_source(
        _e: *mut ges::ffi::GESBaseEffect,
        t: gst::ffi::GstClockTime,
        _v: *mut glib::ffi::GHashTable,
        d: glib::ffi::gpointer,
    ) -> gst::ffi::GstClockTime {
        (t as f64 / *(d as *const f64)) as u64
    }
    unsafe extern "C" fn free(d: *mut c_void) {
        drop(Box::from_raw(d as *mut f64));
    }
    let fx = ges::Effect::new("phosphorspeed").map_err(|e| e.to_string())?;
    if !fx.register_time_property("speed") {
        return Err("GES refused the speed effect".into());
    }
    let ok = unsafe {
        use gst::glib::translate::ToGlibPtr;
        let e: *mut ges::ffi::GESBaseEffect = fx.upcast_ref::<ges::BaseEffect>().to_glib_none().0;
        ges::ffi::ges_base_effect_set_time_translation_funcs(
            e,
            Some(to_sink),
            Some(to_source),
            Box::into_raw(Box::new(speed)) as glib::ffi::gpointer,
            Some(free),
        )
    };
    if ok == glib::ffi::GFALSE {
        return Err("GES refused the speed effect's timing".into());
    }
    Ok(fx)
}
