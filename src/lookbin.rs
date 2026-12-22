// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! `phosphorlook`: everything done to a clip's picture, built on demand.
//!
//! The timeline is rebuilt after every edit. Building crop, colour and
//! effect elements for every clip each time took 50 ms a clip, three seconds
//! for a 60-scene film, though only the clip under the playhead is ever
//! shown. This bin is an empty shell until its clip is about to play.

use gst::glib;
use gst::prelude::*;
use std::sync::Mutex;

mod imp {
    use super::*;
    use gst::subclass::prelude::*;

    #[derive(Default)]
    pub struct Settings {
        /// The elements, in gst-launch form.
        chain: String,
        /// Grade and effects as JSON, for the elements that take them.
        params: String,
        spatial: String,
        built: bool,
    }

    pub struct Look {
        sink: gst::GhostPad,
        src: gst::GhostPad,
        settings: Mutex<Settings>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Look {
        const NAME: &'static str = "PhosphorFilmLook";
        type Type = super::Look;
        type ParentType = gst::Bin;

        fn with_class(klass: &Self::Class) -> Self {
            let pad = |n: &str| {
                gst::GhostPad::from_template(&klass.pad_template(n).expect("template exists"))
            };
            Look {
                sink: pad("sink"),
                src: pad("src"),
                settings: Default::default(),
            }
        }
    }

    impl Look {
        fn build(&self) -> Result<(), String> {
            let mut s = self.settings.lock().unwrap();
            if s.built {
                return Ok(());
            }
            let inner =
                gst::parse::bin_from_description(&s.chain, true).map_err(|e| e.to_string())?;
            for e in inner.iterate_recurse().into_iter().flatten() {
                match e.factory().map(|f| f.name()).as_deref() {
                    Some("phosphorgrade" | "phosphorgradecpu") => {
                        e.set_property("params", &s.params)
                    }
                    Some("phosphorfx") => e.set_property("spatial", &s.spatial),
                    _ => {}
                }
            }
            self.obj().add(&inner).map_err(|e| e.to_string())?;
            for (ghost, n) in [(&self.sink, "sink"), (&self.src, "src")] {
                ghost
                    .set_target(inner.static_pad(n).as_ref())
                    .map_err(|e| e.to_string())?;
            }
            s.built = true;
            Ok(())
        }
    }

    impl ObjectImpl for Look {
        fn properties() -> &'static [glib::ParamSpec] {
            static P: std::sync::OnceLock<Vec<glib::ParamSpec>> = std::sync::OnceLock::new();
            P.get_or_init(|| {
                ["chain", "params", "spatial"]
                    .map(|n| glib::ParamSpecString::builder(n).build())
                    .to_vec()
            })
        }
        fn set_property(&self, _id: usize, value: &glib::Value, p: &glib::ParamSpec) {
            let v = value
                .get::<Option<String>>()
                .ok()
                .flatten()
                .unwrap_or_default();
            let mut s = self.settings.lock().unwrap();
            match p.name() {
                "chain" => s.chain = v,
                "params" => s.params = v,
                _ => s.spatial = v,
            }
        }
        fn property(&self, _id: usize, p: &glib::ParamSpec) -> glib::Value {
            let s = self.settings.lock().unwrap();
            match p.name() {
                "chain" => s.chain.to_value(),
                "params" => s.params.to_value(),
                _ => s.spatial.to_value(),
            }
        }
        fn constructed(&self) {
            self.parent_constructed();
            let o = self.obj();
            o.add_pad(&self.sink).expect("a new bin takes pads");
            o.add_pad(&self.src).expect("a new bin takes pads");
        }
    }

    impl GstObjectImpl for Look {}

    impl ElementImpl for Look {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static M: std::sync::OnceLock<gst::subclass::ElementMetadata> =
                std::sync::OnceLock::new();
            Some(M.get_or_init(|| {
                gst::subclass::ElementMetadata::new(
                    "Phosphor Film look",
                    "Filter/Effect/Video",
                    "Crop, turn, colour and effects, built when the clip plays",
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
                .map(|(n, d)| {
                    gst::PadTemplate::new(n, d, gst::PadPresence::Always, &caps)
                        .expect("valid template")
                })
                .to_vec()
            })
        }
        fn change_state(
            &self,
            t: gst::StateChange,
        ) -> Result<gst::StateChangeSuccess, gst::StateChangeError> {
            if t == gst::StateChange::NullToReady {
                if let Err(e) = self.build() {
                    gst::element_imp_error!(
                        self,
                        gst::CoreError::Failed,
                        ("a clip's look couldn't be built: {e}")
                    );
                    return Err(gst::StateChangeError);
                }
            }
            self.parent_change_state(t)
        }
    }

    impl BinImpl for Look {}
}

glib::wrapper! {
    pub struct Look(ObjectSubclass<imp::Look>) @extends gst::Bin, gst::Element, gst::Object;
}
