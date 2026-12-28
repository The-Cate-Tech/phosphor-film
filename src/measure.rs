// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Measure a lens's real squeeze from a clip: put an oval around something
//! round, and its height over its width is the factor. The number printed
//! on a lens is rounded, and some lenses change up close (docs/DESQUEEZE.md).

use crate::desqueeze::{MAX_FACTOR, MIN_FACTOR};
use crate::media::Still;

/// The box around the oval, in shares of the picture (0..=1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oval {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

/// What a drag that starts at a point does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grab {
    /// Which sides follow the pointer: left, top, right, bottom.
    Sides(bool, bool, bool, bool),
    Move,
    /// Outside: draw a new one from here.
    New,
}

impl Default for Oval {
    fn default() -> Self {
        Oval {
            x0: 0.4,
            y0: 0.3,
            x1: 0.6,
            y1: 0.7,
        }
    }
}

impl Oval {
    /// `near_x`/`near_y`: how close to a side counts as touching it.
    pub fn grab(&self, x: f64, y: f64, near_x: f64, near_y: f64) -> Grab {
        let in_x = x > self.x0 - near_x && x < self.x1 + near_x;
        let in_y = y > self.y0 - near_y && y < self.y1 + near_y;
        if !in_x || !in_y {
            return Grab::New;
        }
        // The nearer of two sides, so a small oval can still be widened.
        let left = (x - self.x0).abs() < near_x && x - self.x0 < self.x1 - x;
        let right = (x - self.x1).abs() < near_x && !left;
        let top = (y - self.y0).abs() < near_y && y - self.y0 < self.y1 - y;
        let bottom = (y - self.y1).abs() < near_y && !top;
        if left || right || top || bottom {
            Grab::Sides(left, top, right, bottom)
        } else {
            Grab::Move
        }
    }

    /// The oval after dragging from (x, y) by (dx, dy).
    pub fn dragged(&self, g: Grab, x: f64, y: f64, dx: f64, dy: f64) -> Oval {
        let c = |v: f64| v.clamp(0.0, 1.0);
        let o = match g {
            Grab::New => Oval {
                x0: x,
                y0: y,
                x1: x + dx,
                y1: y + dy,
            },
            Grab::Move => {
                let dx = dx.clamp(-self.x0, 1.0 - self.x1);
                let dy = dy.clamp(-self.y0, 1.0 - self.y1);
                Oval {
                    x0: self.x0 + dx,
                    y0: self.y0 + dy,
                    x1: self.x1 + dx,
                    y1: self.y1 + dy,
                }
            }
            Grab::Sides(l, t, r, b) => Oval {
                x0: self.x0 + if l { dx } else { 0.0 },
                y0: self.y0 + if t { dy } else { 0.0 },
                x1: self.x1 + if r { dx } else { 0.0 },
                y1: self.y1 + if b { dy } else { 0.0 },
            },
        };
        Oval {
            x0: c(o.x0.min(o.x1)),
            y0: c(o.y0.min(o.y1)),
            x1: c(o.x0.max(o.x1)),
            y1: c(o.y0.max(o.y1)),
        }
    }

    /// The squeeze, for a clip recorded at `w` x `h`. None if the oval is
    /// too small to tell, or isn't squeezed by an amount Film supports.
    pub fn factor(&self, w: u32, h: u32) -> Option<f64> {
        let (ow, oh) = (
            (self.x1 - self.x0) * w as f64,
            (self.y1 - self.y0) * h as f64,
        );
        if ow < 20.0 || oh < 20.0 {
            return None;
        }
        // Steps of 0.005: finer than a hand can place the oval.
        let f = (oh / ow * 200.0).round() / 200.0;
        (MIN_FACTOR..=MAX_FACTOR).contains(&f).then_some(f)
    }
}

impl Oval {
    /// Move the sides onto the edge of the thing they nearly surround. A
    /// hand on a scaled-down picture is out by a pixel or two on every side,
    /// which is enough to turn 1.575x into 1.54x. None: no clear edge here.
    pub fn snapped(&self, s: &Still) -> Option<Oval> {
        let (w, h) = (s.width as f64, s.height as f64);
        // Left, top, right, bottom in pixels of the picture.
        let mut p = [self.x0 * w, self.y0 * h, self.x1 * w, self.y1 * h];
        let small = (p[2] - p[0]).min(p[3] - p[1]);
        if small < 20.0 {
            return None;
        }
        // From a coarse look, which finds the edge, to a fine one.
        let mut reach = (small * 0.08).clamp(3.0, 40.0);
        loop {
            // Up close, several widths together: one alone follows the noise
            // on a soft edge, or can't tell where within it a sharp one is.
            let fine = reach < 4.0;
            let look = |q: &[f64; 4]| match fine {
                true => [1.0, 2.0, 3.0, 5.0].iter().map(|r| edge(s, q, *r)).sum(),
                false => edge(s, q, reach),
            };
            let step = reach / 2.0;
            let mut best: f64 = look(&p);
            for _ in 0..60 {
                let mut better = None;
                // Each side alone, then moving and resizing as a whole.
                for m in [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                    [1.0, 0.0, 1.0, 0.0],
                    [0.0, 1.0, 0.0, 1.0],
                    [1.0, 0.0, -1.0, 0.0],
                    [0.0, 1.0, 0.0, -1.0],
                ] {
                    for dir in [-step, step] {
                        let mut q = p;
                        for (q, m) in q.iter_mut().zip(m) {
                            *q += m * dir;
                        }
                        if q[2] - q[0] < 10.0 || q[3] - q[1] < 10.0 {
                            continue;
                        }
                        let e = look(&q);
                        if e > best + 1e-6 {
                            best = e;
                            better = Some(q);
                        }
                    }
                }
                match better {
                    Some(q) => p = q,
                    None => break,
                }
            }
            if reach <= 0.25 {
                break;
            }
            reach = (reach / 2.0).max(0.25);
        }
        // Judged a little wider than the last look: film edges are soft.
        (edge(s, &p, 3.0) > 8.0).then_some(Oval {
            x0: (p[0] / w).clamp(0.0, 1.0),
            y0: (p[1] / h).clamp(0.0, 1.0),
            x1: (p[2] / w).clamp(0.0, 1.0),
            y1: (p[3] / h).clamp(0.0, 1.0),
        })
    }
}

/// How strongly the picture changes across the oval's line, `reach` pixels
/// to either side, on average all the way round.
fn edge(s: &Still, p: &[f64; 4], reach: f64) -> f64 {
    let (cx, cy) = ((p[0] + p[2]) / 2.0, (p[1] + p[3]) / 2.0);
    let (rx, ry) = ((p[2] - p[0]) / 2.0, (p[3] - p[1]) / 2.0);
    const N: usize = 240;
    let mut sum = 0.0;
    for i in 0..N {
        let (sin, cos) = (i as f64 / N as f64 * std::f64::consts::TAU).sin_cos();
        // Straight out from the line, not from the middle.
        let (nx, ny) = (cos / rx, sin / ry);
        let len = nx.hypot(ny);
        let (nx, ny) = (nx / len * reach, ny / len * reach);
        let (x, y) = (cx + rx * cos, cy + ry * sin);
        let (a, b) = (at(s, x + nx, y + ny), at(s, x - nx, y - ny));
        let d: f64 = (0..3).map(|c| (a[c] - b[c]).abs()).sum::<f64>() / 3.0;
        // One glaring highlight mustn't outweigh the rest of the round.
        sum += d.min(60.0);
    }
    sum / N as f64
}

/// The colour between pixels.
fn at(s: &Still, x: f64, y: f64) -> [f64; 3] {
    // Pixel (0, 0) has its middle at (0.5, 0.5).
    let x = (x - 0.5).clamp(0.0, s.width as f64 - 1.001);
    let y = (y - 0.5).clamp(0.0, s.height as f64 - 1.001);
    let (ix, iy) = (x as usize, y as usize);
    let (fx, fy) = (x - ix as f64, y - iy as f64);
    let px = |x: usize, y: usize, c: usize| s.rgb[(y * s.width as usize + x) * 3 + c] as f64;
    std::array::from_fn(|c| {
        (px(ix, iy, c) * (1.0 - fx) + px(ix + 1, iy, c) * fx) * (1.0 - fy)
            + (px(ix, iy + 1, c) * (1.0 - fx) + px(ix + 1, iy + 1, c) * fx) * fy
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ball squeezed by `f` on a busy, noisy background, `soft` pixels of blur.
    fn ball(f: f64, soft: f64) -> Still {
        let (w, h) = (1200u32, 800u32);
        let (cx, cy, ry) = (610.3, 395.6, 160.0);
        let rx = ry / f;
        let mut seed = 7u32;
        let mut rgb = Vec::new();
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 24) as f64 / 255.0 * 16.0 - 8.0;
                let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
                let r = (dx / rx).hypot(dy / ry);
                // Distance to the edge in pixels, near enough.
                let g = (dx / rx / rx).hypot(dy / ry / ry);
                let far = if g > 0.0 { (r - 1.0) * r / g } else { -99.0 };
                let inside = (0.5 - far / soft).clamp(0.0, 1.0);
                let stripes = if (x / 90) % 2 == 0 { 70.0 } else { 95.0 };
                let shade = 170.0 - 40.0 * dy / ry;
                let v = stripes * (1.0 - inside) + shade * inside + noise;
                rgb.extend([v as u8, (v * 0.8) as u8, (v * 0.6) as u8]);
            }
        }
        Still {
            width: w,
            height: h,
            rgb,
        }
    }

    #[test]
    fn snapping_tells_1575_from_160() {
        for f in [1.33, 1.575, 1.6, 1.8, 2.0] {
            for soft in [1.0, 5.0] {
                let s = ball(f, soft);
                // Placed by hand: every side 4 to 9 pixels out.
                let rx = 160.0 / f;
                let o = Oval {
                    x0: (610.3 - rx - 8.0) / 1200.0,
                    y0: (395.6 - 160.0 + 5.0) / 800.0,
                    x1: (610.3 + rx + 4.0) / 1200.0,
                    y1: (395.6 + 160.0 + 9.0) / 800.0,
                };
                let got = o.snapped(&s).unwrap().factor(1200, 800).unwrap();
                assert!((got - f).abs() < 0.0101, "{f} soft {soft}: {got}");
            }
        }
    }

    #[test]
    fn nothing_there_is_said_so() {
        let s = Still {
            width: 1200,
            height: 800,
            rgb: vec![90; 1200 * 800 * 3],
        };
        assert_eq!(Oval::default().snapped(&s), None);
    }

    #[test]
    fn a_ball_through_a_1575_lens() {
        // 800 pixels tall, squeezed to 800/1.575 wide, in 6K open gate.
        let (w, h) = (5952.0, 3968.0);
        let o = Oval {
            x0: 0.3,
            y0: 0.4,
            x1: 0.3 + 800.0 / 1.575 / w,
            y1: 0.4 + 800.0 / h,
        };
        assert_eq!(o.factor(5952, 3968), Some(1.575));
        // A ball that is round in the file wasn't squeezed.
        let o = Oval {
            x1: 0.3 + 800.0 / w,
            ..o
        };
        assert_eq!(o.factor(5952, 3968), None);
        assert_eq!(Oval { x1: 0.3, ..o }.factor(5952, 3968), None);
    }

    #[test]
    fn dragging() {
        let o = Oval::default();
        let near = |a: Oval, b: [f64; 4]| {
            for (x, y) in [a.x0, a.y0, a.x1, a.y1].into_iter().zip(b) {
                assert!((x - y).abs() < 1e-9, "{a:?} {b:?}");
            }
        };
        let g = o.grab(0.6, 0.5, 0.02, 0.02);
        assert_eq!(g, Grab::Sides(false, false, true, false));
        near(o.dragged(g, 0.6, 0.5, 0.1, 0.3), [0.4, 0.3, 0.7, 0.7]);
        assert_eq!(o.grab(0.5, 0.5, 0.02, 0.02), Grab::Move);
        // Moving into the edge keeps the size.
        near(
            o.dragged(Grab::Move, 0.5, 0.5, 9.0, 0.0),
            [0.8, 0.3, 1.0, 0.7],
        );
        assert_eq!(o.grab(0.1, 0.1, 0.02, 0.02), Grab::New);
        // Drawn from bottom right to top left.
        near(
            o.dragged(Grab::New, 0.3, 0.3, -0.1, -0.2),
            [0.2, 0.1, 0.3, 0.3],
        );
    }
}
