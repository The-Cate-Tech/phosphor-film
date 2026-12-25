// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! A stand-in for a graphics card's encoder, so exports the way NVENC does
//! them are tested on computers without one.
//!
//! What it copies from GStreamer's nvh264enc: it takes pictures with
//! transparency (VUYA) as they are, converts them itself, and then labels
//! the result BT.709 whatever came in. The picture is one x264 frame, over
//! and over.

use gst::glib;
use gst::prelude::*;
use phosphor_film::project::{Canvas, Clip, ClipKind, Project, TrackRef};
use phosphor_film::{codecs, edit, export, gstplugin, media, timeline, titles};
use std::sync::OnceLock;

/// One H.264 key frame (AVC) and its codec_data.
static FRAME: OnceLock<(Vec<u8>, gst::Buffer)> = OnceLock::new();
const NAME: &str = "nvh264enc-standin";
/// The same, under a name Film doesn't know as a graphics card's.
const UNKNOWN: &str = "pf-unknown-card";

mod imp {
    use super::*;
    use gst::subclass::prelude::*;
    use gst_video::prelude::*;
    use gst_video::subclass::prelude::*;

    #[derive(Default)]
    pub struct Card;

    #[glib::object_subclass]
    impl ObjectSubclass for Card {
        const NAME: &'static str = "PfTestCard";
        type Type = super::Card;
        type ParentType = gst_video::VideoEncoder;
    }
    impl ObjectImpl for Card {}
    impl GstObjectImpl for Card {}
    impl ElementImpl for Card {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static M: OnceLock<gst::subclass::ElementMetadata> = OnceLock::new();
            Some(M.get_or_init(|| {
                gst::subclass::ElementMetadata::new("Card", "Codec/Encoder/Video", "test", "test")
            }))
        }
        fn pad_templates() -> &'static [gst::PadTemplate] {
            static T: OnceLock<Vec<gst::PadTemplate>> = OnceLock::new();
            T.get_or_init(|| {
                let t = |n, d, c: &str| {
                    let c: gst::Caps = c.parse().unwrap();
                    gst::PadTemplate::new(n, d, gst::PadPresence::Always, &c).unwrap()
                };
                vec![
                    t(
                        "sink",
                        gst::PadDirection::Sink,
                        "video/x-raw,format={NV12,VUYA},width=[16,4096],height=[16,4096],framerate=[0/1,2147483647/1]",
                    ),
                    t(
                        "src",
                        gst::PadDirection::Src,
                        "video/x-h264,width=[16,4096],height=[16,4096],framerate=[0/1,2147483647/1],\
                         stream-format=avc,alignment=au,profile={main,high,progressive-high,constrained-high}",
                    ),
                ]
            })
        }
    }
    impl VideoEncoderImpl for Card {
        fn set_format(
            &self,
            state: &gst_video::VideoCodecState<'static, gst_video::video_codec_state::Readable>,
        ) -> Result<(), gst::LoggableError> {
            let mut caps: gst::Caps = "video/x-h264,stream-format=avc,alignment=au,profile=high"
                .parse()
                .unwrap();
            caps.make_mut().set("codec_data", &FRAME.get().unwrap().1);
            let me = self.obj();
            let mut out = me
                .set_output_state(caps, Some(state))
                .map_err(|_| gst::loggable_error!(gst::CAT_RUST, "state"))?;
            let i = state.info();
            if i.format() != gst_video::VideoFormat::Nv12 {
                out.set_info(
                    gst_video::VideoInfo::builder(i.format(), i.width(), i.height())
                        .fps(i.fps())
                        .par(i.par())
                        .colorimetry(&"bt709".parse().unwrap())
                        .chroma_site(gst_video::VideoChromaSite::H_COSITED)
                        .build()
                        .unwrap(),
                );
            }
            me.negotiate(out)
                .map_err(|_| gst::loggable_error!(gst::CAT_RUST, "negotiate"))
        }
        fn handle_frame(
            &self,
            mut frame: gst_video::VideoCodecFrame,
        ) -> Result<gst::FlowSuccess, gst::FlowError> {
            frame.set_flags(gst_video::VideoCodecFrameFlags::SYNC_POINT);
            frame.set_output_buffer(gst::Buffer::from_slice(FRAME.get().unwrap().0.clone()));
            self.obj().finish_frame(frame)
        }
    }
}

glib::wrapper! {
    pub struct Card(ObjectSubclass<imp::Card>)
        @extends gst_video::VideoEncoder, gst::Element, gst::Object;
}

fn ready() -> bool {
    gst::init().unwrap();
    if ges::init().is_err()
        || gstplugin::register().is_err()
        || !["x264enc", "avdec_h264"]
            .iter()
            .all(|e| codecs::element_exists(e))
    {
        eprintln!("skipped: no codecs here");
        return false;
    }
    FRAME.get_or_init(|| {
        let p = gst::parse::launch(
            "videotestsrc num-buffers=1 ! video/x-raw,format=NV12,width=640,height=360,framerate=24/1 ! \
             x264enc bframes=0 ! video/x-h264,profile=high,stream-format=avc,alignment=au ! \
             appsink name=s sync=false",
        )
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
        let s = p.by_name("s").unwrap().downcast::<gst_app::AppSink>().unwrap();
        p.set_state(gst::State::Playing).unwrap();
        let x = s.pull_sample().unwrap();
        let data = x.caps().unwrap().structure(0).unwrap().get("codec_data").unwrap();
        let bytes = x.buffer().unwrap().map_readable().unwrap().to_vec();
        p.set_state(gst::State::Null).unwrap();
        for n in [NAME, UNKNOWN] {
            gst::Element::register(None, n, gst::Rank::PRIMARY, Card::static_type()).unwrap();
        }
        (bytes, data)
    });
    true
}

fn plan(encoder: &str) -> export::Plan {
    let all = codecs::available_factories();
    let mut plan = export::plan(
        export::Preset::Jellyfin { hevc: false },
        2.0,
        640,
        360,
        &all,
    )
    .unwrap();
    plan.video_factory = encoder.into();
    plan
}

/// 0.2.0 failed here with "not-negotiated", as on a real NVIDIA card.
#[test]
fn a_film_exports_through_a_graphics_card_encoder() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::default();
    p.canvas = Canvas {
        width: 640,
        height: 360,
        fps_num: 24,
        fps_den: 1,
    };
    let c = Clip {
        id: 0,
        kind: ClipKind::Title(titles::TitleSpec::default()),
        start: 0.0,
        inpoint: 0.0,
        duration: 2.0,
        grade: Default::default(),
        desqueeze: Default::default(),
        volume: 1.0,
        muted: false,
        fx: Default::default(),
    };
    edit::add_clip(&mut p, TrackRef::Video, c, 0.0);
    let out = dir.path().join("card.mkv");
    timeline::render_blocking(&p, &plan(NAME), &out, false, |_| {}).unwrap();
    assert!((media::probe(&out).unwrap().duration - 2.0).abs() < 0.2);
}

/// Options differ between drivers; a missing one mustn't end the program.
#[test]
fn an_option_the_card_lacks_is_left_alone() {
    if !ready() {
        return;
    }
    let x = gst::ElementFactory::make("x264enc").build().unwrap();
    codecs::set_option(&x, "speed-preset", "no-such-speed");
    codecs::set_option(&x, "no-such-option", "1");
    codecs::set_option(&x, "key-int-max", "48");
    assert_eq!(x.property::<u32>("key-int-max"), 48);
}

/// 0.2.1's first trial passed an encoder that every export then failed on.
#[test]
fn the_trial_fails_what_an_export_would() {
    if !ready() {
        return;
    }
    assert_eq!(timeline::try_plan(&plan(NAME)), Ok(()));
    let e = timeline::try_plan(&plan(UNKNOWN)).unwrap_err();
    assert!(e.contains("not-negotiated"), "{e}");
}
