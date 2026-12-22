// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! `phosphorfx`: the effects that need neighbouring pixels or time (blur,
//! VHS, film grain, vignette, flash). CPU, spread over every core. The
//! colour work and the green screen are in the grade element instead, where
//! they run on the GPU.

use crate::fx::Spatial;
use gst::glib;
use rayon::prelude::*;
use std::sync::Mutex;

/// Cheap repeatable noise, 0..1.
#[inline]
fn noise(a: u32, b: u32, c: u32) -> f32 {
    let mut h =
        a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ c.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65535.0
}

/// One horizontal box pass over RGBA, edge pixels repeated.
fn box_h(src: &[u8], dst: &mut [u8], w: usize, r: usize) {
    let n = (2 * r + 1) as u32;
    dst.par_chunks_mut(w * 4)
        .zip(src.par_chunks(w * 4))
        .for_each(|(d, s)| {
            for ch in 0..4 {
                let at = |i: isize| s[i.clamp(0, w as isize - 1) as usize * 4 + ch] as u32;
                let mut sum: u32 = (-(r as isize)..=r as isize).map(at).sum();
                for x in 0..w {
                    d[x * 4 + ch] = ((sum + n / 2) / n) as u8;
                    sum = sum + at(x as isize + r as isize + 1) - at(x as isize - r as isize);
                }
            }
        });
}

fn transpose(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; src.len()];
    out.par_chunks_mut(h * 4).enumerate().for_each(|(x, col)| {
        for y in 0..h {
            col[y * 4..y * 4 + 4].copy_from_slice(&src[(y * w + x) * 4..(y * w + x) * 4 + 4]);
        }
    });
    out
}

/// Blur by shrinking to a quarter, two box passes each way, and stretching
/// back up smoothly: a wide blur of a 4K frame costs little.
fn blur(px: &mut [u8], stride: usize, w: usize, h: usize, amount: f32) {
    let k = if w.min(h) > 400 { 4 } else { 1 };
    let (sw, sh) = (w.div_ceil(k), h.div_ceil(k));
    let mut small = vec![0u8; sw * sh * 4];
    {
        let src: &[u8] = px;
        small
            .par_chunks_mut(sw * 4)
            .enumerate()
            .for_each(|(y, row)| {
                for x in 0..sw {
                    let mut s = [0u32; 4];
                    let mut n = 0;
                    for yy in y * k..((y + 1) * k).min(h) {
                        for xx in x * k..((x + 1) * k).min(w) {
                            let o = yy * stride + xx * 4;
                            for c in 0..4 {
                                s[c] += src[o + c] as u32;
                            }
                            n += 1;
                        }
                    }
                    for c in 0..4 {
                        row[x * 4 + c] = (s[c] / n.max(1)) as u8;
                    }
                }
            });
    }
    // 100 = a radius of about 4% of the picture height.
    let r = ((amount / 100.0 * h as f32 * 0.04 / k as f32).round() as usize)
        .clamp(1, sw.min(sh).max(2) / 2);
    let mut tmp = vec![0u8; small.len()];
    for _ in 0..2 {
        box_h(&small, &mut tmp, sw, r);
        std::mem::swap(&mut small, &mut tmp);
    }
    let mut t = transpose(&small, sw, sh);
    let mut tt = vec![0u8; t.len()];
    for _ in 0..2 {
        box_h(&t, &mut tt, sh, r);
        std::mem::swap(&mut t, &mut tt);
    }
    let small = transpose(&t, sh, sw);
    px.par_chunks_mut(stride)
        .take(h)
        .enumerate()
        .for_each(|(y, row)| {
            let fy = ((y as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
            let (y0, ty) = (fy as usize, fy.fract());
            let y1 = (y0 + 1).min(sh - 1);
            for x in 0..w {
                let fx = ((x as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
                let (x0, tx) = (fx as usize, fx.fract());
                let x1 = (x0 + 1).min(sw - 1);
                for c in 0..4 {
                    let g = |x: usize, y: usize| small[(y * sw + x) * 4 + c] as f32;
                    let a = g(x0, y0) * (1.0 - tx) + g(x1, y0) * tx;
                    let b = g(x0, y1) * (1.0 - tx) + g(x1, y1) * tx;
                    row[x * 4 + c] = (a * (1.0 - ty) + b * ty + 0.5) as u8;
                }
            }
        });
}

/// `t` is the source time in seconds.
pub fn process(px: &mut [u8], stride: usize, w: usize, h: usize, p: &Spatial, t: f64) {
    if w == 0 || h == 0 {
        return;
    }
    if p.blur > 0.0 {
        blur(px, stride, w, h, p.blur.min(100.0));
    }
    let vhs = (p.vhs / 100.0).clamp(0.0, 1.0);
    let grain = (p.grain / 100.0).clamp(0.0, 1.0) * 46.0;
    let vig = (p.vignette / 100.0).clamp(0.0, 1.0);
    let dt = t - p.t0;
    let flash = if p.flash && (0.0..0.35).contains(&dt) {
        (1.0 - dt as f32 / 0.35).powi(2)
    } else {
        0.0
    };
    if vhs == 0.0 && grain == 0.0 && vig == 0.0 && flash == 0.0 {
        return;
    }
    // Tape artefacts have a size on a TV, not in pixels.
    let unit = (h as f32 / 480.0).max(0.25);
    let frame = (t.max(0.0) * 24.0) as u32;
    let bleed = (7.0 * unit * vhs).round() as usize;
    // A torn band drifting up the picture.
    let band = 1.0 - ((t.max(0.0) * 0.13).fract() as f32);
    px.par_chunks_mut(stride)
        .take(h)
        .enumerate()
        .for_each(|(y, row)| {
            let row = &mut row[..w * 4];
            let line = (y as f32 / unit) as u32;
            let ny = y as f32 / h as f32;
            if vhs > 0.0 {
                let src = row.to_vec();
                let near = (1.0 - (ny - band).abs() * 22.0).max(0.0);
                let wob = (noise(line, frame, 1) - 0.5) * 2.2
                    + near * 26.0 * (noise(line / 3, frame, 2) - 0.3);
                let shift = (wob * unit * vhs).round() as isize;
                let at = |x: isize| &src[x.clamp(0, w as isize - 1) as usize * 4..][..4];
                let y_of =
                    |p: &[u8]| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
                // Colour resolution on tape is far lower than brightness.
                let (mut cr, mut cb) = (0f32, 0f32);
                let k = 1.0 / (bleed as f32 + 1.0);
                let dark = if line % 2 == 0 { 1.0 } else { 1.0 - 0.14 * vhs };
                for x in 0..w {
                    let p = at(x as isize + shift);
                    let yv = y_of(p);
                    let q = at(x as isize + shift - bleed as isize / 2);
                    let qy = y_of(q);
                    cr += (q[0] as f32 - qy - cr) * k;
                    cb += (q[2] as f32 - qy - cb) * k;
                    let nz = (noise((x as f32 / unit) as u32, line, frame) - 0.5)
                        * (22.0 + near * 90.0)
                        * vhs;
                    let yy = (yv * dark + nz) * (1.0 - 0.06 * vhs) + 10.0 * vhs;
                    let (r, b) = (yy + cr * (1.0 + 0.2 * vhs), yy + cb);
                    let g = (yy - 0.299 * r - 0.114 * b) / 0.587;
                    row[x * 4] = r.clamp(0.0, 255.0) as u8;
                    row[x * 4 + 1] = g.clamp(0.0, 255.0) as u8;
                    row[x * 4 + 2] = b.clamp(0.0, 255.0) as u8;
                }
            }
            if grain > 0.0 || vig > 0.0 || flash > 0.0 {
                let gs = (unit * 0.8).max(1.0);
                for x in 0..w {
                    let nz = if grain > 0.0 {
                        (noise(
                            (x as f32 / gs) as u32,
                            (y as f32 / gs) as u32,
                            frame ^ 0x5a5a,
                        ) - 0.5)
                            * grain
                    } else {
                        0.0
                    };
                    let dx = x as f32 / w as f32 - 0.5;
                    let dy = ny - 0.5;
                    let m = 1.0 - vig * ((dx * dx + dy * dy) * 2.0).powf(1.2);
                    for c in 0..3 {
                        let v = (row[x * 4 + c] as f32 + nz) * m;
                        row[x * 4 + c] = (v + (255.0 - v) * flash).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        });
}

mod imp {
    use super::*;
    use gst_base::subclass::prelude::*;
    use gst_video::prelude::*;
    use gst_video::subclass::prelude::*;

    #[derive(Default)]
    pub struct Fx {
        params: Mutex<String>,
        parsed: Mutex<Spatial>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Fx {
        const NAME: &'static str = "PhosphorFilmFx";
        type Type = super::Fx;
        type ParentType = gst_video::VideoFilter;
    }

    impl ObjectImpl for Fx {
        fn properties() -> &'static [glib::ParamSpec] {
            static P: std::sync::OnceLock<Vec<glib::ParamSpec>> = std::sync::OnceLock::new();
            P.get_or_init(|| {
                vec![glib::ParamSpecString::builder("spatial")
                    .nick("Effects")
                    .blurb("Spatial as JSON")
                    .mutable_playing()
                    .build()]
            })
        }
        fn set_property(&self, _id: usize, value: &glib::Value, _p: &glib::ParamSpec) {
            let json = value
                .get::<Option<String>>()
                .ok()
                .flatten()
                .unwrap_or_default();
            *self.parsed.lock().unwrap() = serde_json::from_str(&json).unwrap_or_default();
            *self.params.lock().unwrap() = json;
        }
        fn property(&self, _id: usize, _p: &glib::ParamSpec) -> glib::Value {
            self.params.lock().unwrap().to_value()
        }
    }

    impl GstObjectImpl for Fx {}

    impl ElementImpl for Fx {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static M: std::sync::OnceLock<gst::subclass::ElementMetadata> =
                std::sync::OnceLock::new();
            Some(M.get_or_init(|| {
                gst::subclass::ElementMetadata::new(
                    "Phosphor Film effects",
                    "Filter/Effect/Video",
                    "Blur, VHS, grain, vignette and flash",
                    "Dennis Walter Godowsky",
                )
            }))
        }
        fn pad_templates() -> &'static [gst::PadTemplate] {
            static T: std::sync::OnceLock<Vec<gst::PadTemplate>> = std::sync::OnceLock::new();
            T.get_or_init(|| {
                let caps = gst_video::VideoCapsBuilder::new()
                    .format(gst_video::VideoFormat::Rgba)
                    .build();
                [
                    ("src", gst::PadDirection::Src),
                    ("sink", gst::PadDirection::Sink),
                ]
                .map(|(n, d)| gst::PadTemplate::new(n, d, gst::PadPresence::Always, &caps).unwrap())
                .to_vec()
            })
        }
    }

    impl BaseTransformImpl for Fx {
        const MODE: gst_base::subclass::BaseTransformMode =
            gst_base::subclass::BaseTransformMode::AlwaysInPlace;
        const PASSTHROUGH_ON_SAME_CAPS: bool = false;
        const TRANSFORM_IP_ON_PASSTHROUGH: bool = false;
    }

    impl VideoFilterImpl for Fx {
        fn transform_frame_ip(
            &self,
            frame: &mut gst_video::VideoFrameRef<&mut gst::BufferRef>,
        ) -> Result<gst::FlowSuccess, gst::FlowError> {
            let p = *self.parsed.lock().unwrap();
            let t = frame
                .buffer()
                .pts()
                .map(|t| t.nseconds() as f64 / 1e9)
                .unwrap_or(0.0);
            let (w, h) = (frame.width() as usize, frame.height() as usize);
            let stride = frame.plane_stride()[0] as usize;
            let data = frame.plane_data_mut(0).map_err(|_| gst::FlowError::Error)?;
            process(data, stride, w, h, &p, t);
            Ok(gst::FlowSuccess::Ok)
        }
    }
}

glib::wrapper! {
    pub struct Fx(ObjectSubclass<imp::Fx>) @extends gst_video::VideoFilter, gst_base::BaseTransform, gst::Element, gst::Object;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: usize, h: usize) -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| {
                if (i % w) < w / 2 {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 255, 255]
                }
            })
            .collect()
    }

    #[test]
    fn every_effect_on_awkward_sizes() {
        let all = Spatial {
            blur: 100.0,
            vhs: 100.0,
            grain: 100.0,
            vignette: 100.0,
            flash: true,
            t0: 0.0,
        };
        for (w, h) in [(1, 1), (2, 3), (17, 5), (641, 403), (5, 900)] {
            let mut f = frame(w, h);
            process(&mut f, w * 4, w, h, &all, 0.1);
            process(&mut f, w * 4, w, h, &all, 999.7);
        }
    }

    #[test]
    fn blur_softens_edges_and_keeps_flat_areas() {
        let (w, h) = (800, 450);
        let mut f = frame(w, h);
        process(
            &mut f,
            w * 4,
            w,
            h,
            &Spatial {
                blur: 80.0,
                ..Default::default()
            },
            0.0,
        );
        let px = |x: usize| &f[(200 * w + x) * 4..][..3];
        assert_eq!(px(20), &[255, 0, 0]);
        assert!(px(w / 2)[0] > 90 && px(w / 2)[0] < 165, "{:?}", px(w / 2));
    }

    #[test]
    fn flash_fades_away() {
        let s = Spatial {
            flash: true,
            t0: 5.0,
            ..Default::default()
        };
        let mut a = vec![10u8; 16 * 16 * 4];
        process(&mut a, 64, 16, 16, &s, 5.0);
        assert!(a[0] > 250);
        let mut b = vec![10u8; 16 * 16 * 4];
        process(&mut b, 64, 16, 16, &s, 6.0);
        assert_eq!(b[0], 10);
    }
}
