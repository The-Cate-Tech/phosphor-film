// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Film's own GStreamer elements, registered inside the app (no system
//! plugin is installed):
//!
//! * `phosphorgrade` — the grade on the GPU (GstGL fragment shader sampling
//!   the baked grade table).
//! * `phosphorgradecpu` — the same table sampled on the CPU, for machines
//!   without working OpenGL. Same look, slower.
//!
//! Both take one property, `params`: the clip's `GradeParams` as JSON.

use crate::grade::{self, GradeParams};
use crate::lut::Lut3d;
use gst::glib;
use gst::prelude::*;
use std::collections::HashMap;
use std::sync::Mutex;

/// Loaded LUT files, shared by every grade element (a 65^3 LUT is ~3 MB).
static LUT_CACHE: Mutex<Option<HashMap<String, std::sync::Arc<Lut3d>>>> = Mutex::new(None);

pub fn cached_lut(path: &str) -> Result<std::sync::Arc<Lut3d>, String> {
    let mut g = LUT_CACHE.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    if let Some(l) = map.get(path) {
        return Ok(l.clone());
    }
    let l = std::sync::Arc::new(
        crate::lut::load(std::path::Path::new(path)).map_err(|e| e.to_string())?,
    );
    map.insert(path.to_string(), l.clone());
    Ok(l)
}

fn bake_from_json(json: &str, size: usize) -> Result<Lut3d, String> {
    let p: GradeParams = if json.trim().is_empty() {
        GradeParams::default()
    } else {
        serde_json::from_str(json).map_err(|e| e.to_string())?
    };
    let p = p.clamped();
    let lut = match &p.lut {
        Some(path) => Some(cached_lut(path)?),
        None => None,
    };
    Ok(grade::bake(&p, lut.as_deref(), size))
}

/// GES built by scripts/build-ges.sh lives under /usr/local (or ~/.local);
/// add its plugin folders so GStreamer finds them without any setup.
pub fn add_local_plugin_paths() {
    let mut extra: Vec<String> = Vec::new();
    let home = std::env::var("HOME").unwrap_or_default();
    for base in [
        // The RPM's private GES.
        "/usr/lib64/phosphor-film",
        "/usr/local/lib64",
        "/usr/local/lib",
        &format!("{home}/.local/lib64"),
        &format!("{home}/.local/lib"),
    ] {
        let p = format!("{base}/gstreamer-1.0");
        if std::path::Path::new(&p).join("libgstnle.so").exists() {
            extra.push(p);
        }
    }
    if extra.is_empty() {
        return;
    }
    if let Ok(cur) = std::env::var("GST_PLUGIN_PATH") {
        extra.push(cur);
    }
    std::env::set_var("GST_PLUGIN_PATH", extra.join(":"));
}

pub fn register() -> Result<(), glib::BoolError> {
    // Film draws through its own GTK 4 paintable sink. Keep GStreamer's
    // GTK 3 / Wayland window sinks out of auto-selection: picked without a
    // display (exports, tests) gtkwaylandsink crashes (seen on Debian 13).
    for name in ["gtkwaylandsink", "gtksink", "gtkglsink", "waylandsink"] {
        if let Some(f) = gst::ElementFactory::find(name) {
            f.set_rank(gst::Rank::NONE);
        }
    }
    gst::Element::register(
        None,
        "phosphorgrade",
        gst::Rank::NONE,
        GlGrade::static_type(),
    )?;
    gst::Element::register(
        None,
        "phosphorgradecpu",
        gst::Rank::NONE,
        CpuGrade::static_type(),
    )?;
    gst::Element::register(
        None,
        "phosphorlook",
        gst::Rank::NONE,
        crate::lookbin::Look::static_type(),
    )?;
    gst::Element::register(
        None,
        "phosphorspeed",
        gst::Rank::NONE,
        crate::speedelement::Speed::static_type(),
    )?;
    gst::Element::register(
        None,
        "phosphorfx",
        gst::Rank::NONE,
        crate::fxelement::Fx::static_type(),
    )?;
    gstgtk4::plugin_register_static()?;
    Ok(())
}

/// Description of the bin a GES effect should use for the grade.
pub fn grade_bin(gpu: bool) -> &'static str {
    if gpu {
        "glupload ! glcolorconvert ! phosphorgrade ! glcolorconvert ! gldownload"
    } else {
        "videoconvert ! video/x-raw,format=RGBA ! phosphorgradecpu"
    }
}

/// Can this machine run the GPU grade? Tries to build and start a tiny
/// pipeline once.
pub fn gpu_grade_works() -> bool {
    let p = match gst::parse::launch(
        "videotestsrc num-buffers=2 ! video/x-raw,width=64,height=36 ! \
         glupload ! glcolorconvert ! phosphorgrade ! glcolorconvert ! gldownload ! fakesink",
    ) {
        Ok(p) => p,
        Err(_) => return false,
    };
    let ok = p.set_state(gst::State::Playing).is_ok();
    let mut good = false;
    if ok {
        if let Some(bus) = p.bus() {
            for msg in bus.iter_timed(gst::ClockTime::from_seconds(5)) {
                match msg.view() {
                    gst::MessageView::Eos(_) => {
                        good = true;
                        break;
                    }
                    gst::MessageView::Error(_) => break,
                    _ => {}
                }
            }
        }
    }
    let _ = p.set_state(gst::State::Null);
    good
}

// ---------------------------------------------------------------- GPU element

mod gl_imp {
    use super::*;
    use gst_base::subclass::prelude::*;
    use gst_gl::prelude::*;
    use gst_gl::subclass::prelude::*;
    use gst_gl::subclass::GLFilterMode;

    #[derive(Default)]
    struct GlState {
        shader: Option<gst_gl::GLShader>,
        texture: u32,
        lut_size: usize,
        max_size: usize,
        dirty: bool,
    }

    #[derive(Default)]
    pub struct GlGrade {
        params: Mutex<String>,
        state: Mutex<GlState>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GlGrade {
        const NAME: &'static str = "PhosphorFilmGlGrade";
        type Type = super::GlGrade;
        type ParentType = gst_gl::GLFilter;
    }

    impl ObjectImpl for GlGrade {
        fn properties() -> &'static [glib::ParamSpec] {
            static P: std::sync::OnceLock<Vec<glib::ParamSpec>> = std::sync::OnceLock::new();
            P.get_or_init(|| {
                vec![glib::ParamSpecString::builder("params")
                    .nick("Grade")
                    .blurb("GradeParams as JSON")
                    .mutable_playing()
                    .build()]
            })
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            if pspec.name() == "params" {
                *self.params.lock().unwrap() = value
                    .get::<Option<String>>()
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                self.state.lock().unwrap().dirty = true;
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "params" => self.params.lock().unwrap().to_value(),
                _ => unreachable!(),
            }
        }
    }

    impl GstObjectImpl for GlGrade {}

    impl ElementImpl for GlGrade {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static M: std::sync::OnceLock<gst::subclass::ElementMetadata> =
                std::sync::OnceLock::new();
            Some(M.get_or_init(|| {
                gst::subclass::ElementMetadata::new(
                    "Phosphor Film grade (GPU)",
                    "Filter/Effect/Video",
                    "LUT, white balance, brightness, shadows and highlights on the GPU",
                    "Dennis Walter Godowsky",
                )
            }))
        }
    }

    impl BaseTransformImpl for GlGrade {
        const MODE: gst_base::subclass::BaseTransformMode =
            gst_base::subclass::BaseTransformMode::NeverInPlace;
        const PASSTHROUGH_ON_SAME_CAPS: bool = false;
        const TRANSFORM_IP_ON_PASSTHROUGH: bool = false;
    }

    impl GLBaseFilterImpl for GlGrade {
        fn gl_start(&self) -> Result<(), gst::LoggableError> {
            // The base class holds its lock while calling gl_start, so ask
            // GL for the context current on this (the GL) thread instead.
            let ctx = gst_gl::GLContext::current()
                .ok_or_else(|| gst::loggable_error!(gst::CAT_RUST, "no GL context"))?;
            gl::load_with(|s| ctx.proc_address(s) as *const _);
            let vert = gst_gl::GLSLStage::new_default_vertex(&ctx);
            let frag = gst_gl::GLSLStage::with_strings(
                &ctx,
                gl::FRAGMENT_SHADER,
                gst_gl::GLSLVersion::None,
                gst_gl::GLSLProfile::ES | gst_gl::GLSLProfile::COMPATIBILITY,
                &[grade::FRAGMENT],
            );
            let shader = gst_gl::GLShader::new(&ctx);
            shader
                .compile_attach_stage(&vert)
                .and_then(|_| shader.compile_attach_stage(&frag))
                .and_then(|_| shader.link())
                .map_err(|e| gst::loggable_error!(gst::CAT_RUST, "grade shader: {}", e))?;
            let mut max = 0i32;
            unsafe { gl::GetIntegerv(gl::MAX_TEXTURE_SIZE, &mut max) };
            let mut st = self.state.lock().unwrap();
            st.shader = Some(shader);
            st.max_size = max.max(0) as usize;
            st.dirty = true;
            drop(st);
            self.parent_gl_start()
        }

        fn gl_stop(&self) {
            let mut st = self.state.lock().unwrap();
            if st.texture != 0 {
                unsafe { gl::DeleteTextures(1, &st.texture) };
                st.texture = 0;
            }
            st.shader = None;
            drop(st);
            self.parent_gl_stop()
        }
    }

    impl GLFilterImpl for GlGrade {
        const MODE: GLFilterMode = GLFilterMode::Texture;

        fn filter_texture(
            &self,
            input: &gst_gl::GLMemory,
            output: &gst_gl::GLMemory,
        ) -> Result<(), gst::LoggableError> {
            let mut st = self.state.lock().unwrap();
            if st.dirty || st.texture == 0 {
                // 65^3 needs a 4225-wide texture; fall back to 33 on small GPUs.
                let size = if st.max_size >= 65 * 65 { 65 } else { 33 };
                let json = self.params.lock().unwrap().clone();
                let table = bake_from_json(&json, size).unwrap_or_else(|e| {
                    gst::warning!(gst::CAT_RUST, imp = self, "grade not applied: {e}");
                    Lut3d::identity(size)
                });
                let (w, h, px) = table.atlas_rgba();
                unsafe {
                    if st.texture == 0 {
                        gl::GenTextures(1, &mut st.texture);
                    }
                    gl::BindTexture(gl::TEXTURE_2D, st.texture);
                    gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST as i32);
                    gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST as i32);
                    gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE as i32);
                    gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE as i32);
                    let ctx = gst_gl::GLContext::current().unwrap();
                    if ctx.gl_api().contains(gst_gl::GLAPI::OPENGL3)
                        || ctx.gl_api().contains(gst_gl::GLAPI::OPENGL)
                    {
                        gl::TexImage2D(
                            gl::TEXTURE_2D,
                            0,
                            gl::RGBA16F as i32,
                            w as i32,
                            h as i32,
                            0,
                            gl::RGBA,
                            gl::FLOAT,
                            px.as_ptr() as *const _,
                        );
                    } else {
                        let bytes: Vec<u8> = px
                            .iter()
                            .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
                            .collect();
                        gl::TexImage2D(
                            gl::TEXTURE_2D,
                            0,
                            gl::RGBA as i32,
                            w as i32,
                            h as i32,
                            0,
                            gl::RGBA,
                            gl::UNSIGNED_BYTE,
                            bytes.as_ptr() as *const _,
                        );
                    }
                    gl::BindTexture(gl::TEXTURE_2D, 0);
                }
                st.lut_size = size;
                st.dirty = false;
            }
            let shader = st
                .shader
                .clone()
                .ok_or_else(|| gst::loggable_error!(gst::CAT_RUST, "no shader"))?;
            // GstGL binds the input frame to texture unit 1 when it draws,
            // so the grade table goes on unit 2.
            shader.use_();
            unsafe {
                gl::ActiveTexture(gl::TEXTURE2);
                gl::BindTexture(gl::TEXTURE_2D, st.texture);
                gl::ActiveTexture(gl::TEXTURE0);
            }
            shader.set_uniform_1i("lut", 2);
            shader.set_uniform_1f("lut_size", st.lut_size as f32);
            drop(st);
            self.obj()
                .render_to_target_with_shader(input, output, &shader);
            Ok(())
        }
    }
}

glib::wrapper! {
    pub struct GlGrade(ObjectSubclass<gl_imp::GlGrade>) @extends gst_gl::GLFilter, gst_gl::GLBaseFilter, gst_base::BaseTransform, gst::Element, gst::Object;
}

// ---------------------------------------------------------------- CPU element

mod cpu_imp {
    use super::*;
    use gst_base::subclass::prelude::*;
    use gst_video::prelude::*;
    use gst_video::subclass::prelude::*;
    use rayon::prelude::*;

    #[derive(Default)]
    pub struct CpuGrade {
        params: Mutex<String>,
        table: Mutex<Option<std::sync::Arc<Lut3d>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CpuGrade {
        const NAME: &'static str = "PhosphorFilmCpuGrade";
        type Type = super::CpuGrade;
        type ParentType = gst_video::VideoFilter;
    }

    impl ObjectImpl for CpuGrade {
        fn properties() -> &'static [glib::ParamSpec] {
            static P: std::sync::OnceLock<Vec<glib::ParamSpec>> = std::sync::OnceLock::new();
            P.get_or_init(|| {
                vec![glib::ParamSpecString::builder("params")
                    .nick("Grade")
                    .blurb("GradeParams as JSON")
                    .mutable_playing()
                    .build()]
            })
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            if pspec.name() == "params" {
                let json = value
                    .get::<Option<String>>()
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let table = bake_from_json(&json, 33).unwrap_or_else(|e| {
                    gst::warning!(gst::CAT_RUST, imp = self, "grade not applied: {e}");
                    Lut3d::identity(33)
                });
                *self.table.lock().unwrap() = Some(std::sync::Arc::new(table));
                *self.params.lock().unwrap() = json;
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "params" => self.params.lock().unwrap().to_value(),
                _ => unreachable!(),
            }
        }
    }

    impl GstObjectImpl for CpuGrade {}

    impl ElementImpl for CpuGrade {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static M: std::sync::OnceLock<gst::subclass::ElementMetadata> =
                std::sync::OnceLock::new();
            Some(M.get_or_init(|| {
                gst::subclass::ElementMetadata::new(
                    "Phosphor Film grade (CPU)",
                    "Filter/Effect/Video",
                    "The GPU grade's fallback: same table, sampled on the CPU",
                    "Dennis Walter Godowsky",
                )
            }))
        }

        fn pad_templates() -> &'static [gst::PadTemplate] {
            static T: std::sync::OnceLock<Vec<gst::PadTemplate>> = std::sync::OnceLock::new();
            T.get_or_init(|| {
                let caps = gst_video::VideoCapsBuilder::new()
                    .format_list([
                        gst_video::VideoFormat::Rgba,
                        gst_video::VideoFormat::Rgbx,
                        gst_video::VideoFormat::Bgra,
                        gst_video::VideoFormat::Bgrx,
                    ])
                    .build();
                vec![
                    gst::PadTemplate::new(
                        "src",
                        gst::PadDirection::Src,
                        gst::PadPresence::Always,
                        &caps,
                    )
                    .unwrap(),
                    gst::PadTemplate::new(
                        "sink",
                        gst::PadDirection::Sink,
                        gst::PadPresence::Always,
                        &caps,
                    )
                    .unwrap(),
                ]
            })
        }
    }

    impl BaseTransformImpl for CpuGrade {
        const MODE: gst_base::subclass::BaseTransformMode =
            gst_base::subclass::BaseTransformMode::AlwaysInPlace;
        const PASSTHROUGH_ON_SAME_CAPS: bool = false;
        const TRANSFORM_IP_ON_PASSTHROUGH: bool = false;
    }

    impl VideoFilterImpl for CpuGrade {
        fn transform_frame_ip(
            &self,
            frame: &mut gst_video::VideoFrameRef<&mut gst::BufferRef>,
        ) -> Result<gst::FlowSuccess, gst::FlowError> {
            let table = match self.table.lock().unwrap().clone() {
                Some(t) => t,
                None => return Ok(gst::FlowSuccess::Ok),
            };
            let bgr = matches!(
                frame.format(),
                gst_video::VideoFormat::Bgra | gst_video::VideoFormat::Bgrx
            );
            let keyed = table.alpha.is_some();
            let width = frame.width() as usize;
            let stride = frame.plane_stride()[0] as usize;
            let data = frame.plane_data_mut(0).map_err(|_| gst::FlowError::Error)?;
            data.par_chunks_mut(stride).for_each(|row| {
                for px in row[..width * 4].chunks_exact_mut(4) {
                    let (ri, bi) = if bgr { (2, 0) } else { (0, 2) };
                    let rgb = [
                        px[ri] as f32 / 255.0,
                        px[1] as f32 / 255.0,
                        px[bi] as f32 / 255.0,
                    ];
                    let o = table.apply_rgba(rgb);
                    px[ri] = (o[0] * 255.0 + 0.5) as u8;
                    px[1] = (o[1] * 255.0 + 0.5) as u8;
                    px[bi] = (o[2] * 255.0 + 0.5) as u8;
                    if keyed {
                        px[3] = (px[3] as f32 * o[3] + 0.5) as u8;
                    }
                }
            });
            Ok(gst::FlowSuccess::Ok)
        }
    }
}

glib::wrapper! {
    pub struct CpuGrade(ObjectSubclass<cpu_imp::CpuGrade>) @extends gst_video::VideoFilter, gst_base::BaseTransform, gst::Element, gst::Object;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            gst::init().unwrap();
            register().unwrap();
        });
    }

    /// Push one solid-colour frame through `desc` and read back the middle pixel.
    fn run(desc_mid: &str, params: &str, rgb: [u8; 3]) -> Option<[u8; 3]> {
        init();
        let color = 0xFF00_0000u32 | (rgb[0] as u32) << 16 | (rgb[1] as u32) << 8 | rgb[2] as u32;
        let p = gst::parse::launch(&format!(
            "videotestsrc pattern=solid-color foreground-color={color} num-buffers=1 ! \
             video/x-raw,format=RGBA,width=32,height=16 ! {desc_mid} ! videoconvert ! \
             video/x-raw,format=RGBA ! appsink name=s"
        ))
        .ok()?
        .downcast::<gst::Pipeline>()
        .ok()?;
        let grade = p.iterate_elements().into_iter().flatten().find(|e| {
            let n = e
                .factory()
                .map(|f| f.name().to_string())
                .unwrap_or_default();
            n == "phosphorgrade" || n == "phosphorgradecpu"
        })?;
        grade.set_property("params", params);
        let sink = p.by_name("s")?.downcast::<gst_app::AppSink>().ok()?;
        p.set_state(gst::State::Playing).ok()?;
        let sample = sink.try_pull_sample(gst::ClockTime::from_seconds(10));
        let _ = p.set_state(gst::State::Null);
        let sample = sample?;
        let buf = sample.buffer()?;
        let map = buf.map_readable().ok()?;
        let o = (8 * 32 + 16) * 4;
        Some([map[o], map[o + 1], map[o + 2]])
    }

    #[test]
    fn cpu_element_matches_math() {
        let p = GradeParams {
            temperature: 50.0,
            brightness: 0.5,
            ..Default::default()
        };
        let json = serde_json::to_string(&p).unwrap();
        let got = run("phosphorgradecpu", &json, [100, 120, 140]).expect("pipeline ran");
        let want = grade::apply(&p, None, [100.0 / 255.0, 120.0 / 255.0, 140.0 / 255.0]);
        for i in 0..3 {
            assert!(
                (got[i] as f32 - want[i] * 255.0).abs() <= 2.0,
                "{got:?} vs {want:?}"
            );
        }
    }

    /// Runs only where OpenGL works (here: Mesa under Xvfb in CI).
    #[test]
    fn gpu_element_matches_cpu_element() {
        init();
        if std::env::var("DISPLAY").is_err() && std::env::var("WAYLAND_DISPLAY").is_err() {
            eprintln!("skipped: no display for OpenGL");
            return;
        }
        let p = GradeParams {
            temperature: -40.0,
            shadows: 50.0,
            highlights: -30.0,
            ..Default::default()
        };
        let json = serde_json::to_string(&p).unwrap();
        let cpu = run("phosphorgradecpu", &json, [60, 90, 200]).unwrap();
        let gpu = run(
            "glupload ! glcolorconvert ! phosphorgrade ! glcolorconvert ! gldownload",
            &json,
            [60, 90, 200],
        )
        .expect("GPU pipeline ran");
        for i in 0..3 {
            assert!(
                (cpu[i] as i32 - gpu[i] as i32).abs() <= 3,
                "cpu {cpu:?} gpu {gpu:?}"
            );
        }
    }
}
