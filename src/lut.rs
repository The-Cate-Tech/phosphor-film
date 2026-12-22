// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! LUT loading. Two file types are accepted, because those are the two that
//! LUT packs (including Panasonic's V-Log packs) are shipped as:
//!
//! * `.cube` — the Adobe/Resolve cube format. 1D (`LUT_1D_SIZE`) and 3D
//!   (`LUT_3D_SIZE`), with optional `DOMAIN_MIN`/`DOMAIN_MAX` and `TITLE`.
//! * `.lut` — not one format but a family. We read the two that turn up in
//!   practice: cube syntax saved with a `.lut` name (very common), and the
//!   Autodesk/Discreet 1D table (`LUT: 3 4096` header, or bare integer rows).
//!
//! Everything is normalised to a 3D table of `size^3` RGB floats so the GPU
//! and CPU paths only ever see one shape. 1D LUTs are expanded into a 3D
//! table (each channel looked up on its own), which is exact at the lattice
//! points and very close between them.

use std::fmt;
use std::path::Path;

/// A 3D LUT, red changing fastest (the cube file order).
#[derive(Clone, Debug, PartialEq)]
pub struct Lut3d {
    pub title: String,
    pub size: usize,
    /// `size^3` entries, index = r + g*size + b*size*size.
    pub data: Vec<[f32; 3]>,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    /// Opacity per entry (green screen). None = fully opaque.
    pub alpha: Option<Vec<f32>>,
}

#[derive(Debug, PartialEq)]
pub enum LutError {
    Io(String),
    UnknownExtension(String),
    Parse { line: usize, msg: String },
    WrongCount { expected: usize, found: usize },
    TooLarge(usize),
    Empty,
}

impl fmt::Display for LutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LutError::Io(e) => write!(f, "could not read the file: {e}"),
            LutError::UnknownExtension(e) => {
                write!(f, "\"{e}\" files aren't supported yet; use .cube or .lut")
            }
            LutError::Parse { line, msg } => write!(f, "line {line}: {msg}"),
            LutError::WrongCount { expected, found } => {
                write!(f, "expected {expected} colour rows, found {found}")
            }
            LutError::TooLarge(n) => write!(f, "LUT size {n} is larger than the 65 we support"),
            LutError::Empty => write!(f, "no LUT data found in the file"),
        }
    }
}

/// Largest 3D size accepted. 65 is the biggest size grading tools write.
pub const MAX_3D: usize = 65;
/// 1D LUTs are expanded into a 3D table of this size.
const EXPAND_1D_TO: usize = 33;

pub fn load(path: &Path) -> Result<Lut3d, LutError> {
    let text = std::fs::read_to_string(path).map_err(|e| LutError::Io(e.to_string()))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut lut = match ext.as_str() {
        "cube" => parse_cube(&text)?,
        "lut" => parse_lut(&text)?,
        other => return Err(LutError::UnknownExtension(other.to_string())),
    };
    if lut.title.is_empty() {
        lut.title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("LUT")
            .to_string();
    }
    Ok(lut)
}

fn floats(line: &str, n: usize, lineno: usize) -> Result<Vec<f32>, LutError> {
    let v: Result<Vec<f32>, _> = line.split_whitespace().map(|t| t.parse::<f32>()).collect();
    let v = v.map_err(|_| LutError::Parse {
        line: lineno,
        msg: format!("expected {n} numbers"),
    })?;
    if v.len() != n {
        return Err(LutError::Parse {
            line: lineno,
            msg: format!("expected {n} numbers, found {}", v.len()),
        });
    }
    Ok(v)
}

pub fn parse_cube(text: &str) -> Result<Lut3d, LutError> {
    let mut title = String::new();
    let mut size3 = 0usize;
    let mut size1 = 0usize;
    let mut dmin = [0.0f32; 3];
    let mut dmax = [1.0f32; 3];
    let mut rows: Vec<[f32; 3]> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let lineno = i + 1;
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let key = it.next().unwrap_or("");
        let rest = line[key.len()..].trim();
        match key {
            "TITLE" => title = rest.trim_matches('"').to_string(),
            "LUT_3D_SIZE" => {
                size3 = rest.parse().map_err(|_| LutError::Parse {
                    line: lineno,
                    msg: "bad LUT_3D_SIZE".into(),
                })?
            }
            "LUT_1D_SIZE" => {
                size1 = rest.parse().map_err(|_| LutError::Parse {
                    line: lineno,
                    msg: "bad LUT_1D_SIZE".into(),
                })?
            }
            "DOMAIN_MIN" => {
                let v = floats(rest, 3, lineno)?;
                dmin = [v[0], v[1], v[2]];
            }
            "DOMAIN_MAX" => {
                let v = floats(rest, 3, lineno)?;
                dmax = [v[0], v[1], v[2]];
            }
            // Keywords some tools add that don't change the table.
            "LUT_3D_INPUT_RANGE" | "LUT_1D_INPUT_RANGE" => {
                let v = floats(rest, 2, lineno)?;
                dmin = [v[0]; 3];
                dmax = [v[1]; 3];
            }
            k if k
                .chars()
                .next()
                .map(|c| c.is_ascii_alphabetic())
                .unwrap_or(false) =>
            {
                // Unknown keyword: ignored, as the format allows.
            }
            _ => {
                let v = floats(line, 3, lineno)?;
                rows.push([v[0], v[1], v[2]]);
            }
        }
    }
    if size3 > 0 {
        if !(2..=MAX_3D).contains(&size3) {
            return Err(LutError::TooLarge(size3));
        }
        let expected = size3 * size3 * size3;
        if rows.len() != expected {
            return Err(LutError::WrongCount {
                expected,
                found: rows.len(),
            });
        }
        Ok(Lut3d {
            title,
            size: size3,
            data: rows,
            domain_min: dmin,
            domain_max: dmax,
            alpha: None,
        })
    } else if size1 > 0 {
        if rows.len() != size1 {
            return Err(LutError::WrongCount {
                expected: size1,
                found: rows.len(),
            });
        }
        Ok(expand_1d(title, &rows, dmin, dmax))
    } else {
        Err(LutError::Empty)
    }
}

/// `.lut`: cube syntax if it has cube keywords, otherwise Discreet 1D.
pub fn parse_lut(text: &str) -> Result<Lut3d, LutError> {
    if text.contains("LUT_3D_SIZE") || text.contains("LUT_1D_SIZE") {
        return parse_cube(text);
    }
    // Discreet/Autodesk 1D: optional "LUT: <channels> <length>" header, then
    // integer rows (one value per channel, or one shared value per row).
    let mut rows: Vec<[f32; 3]> = Vec::new();
    let mut declared_len = 0usize;
    let mut max_val = 0f32;
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(h) = line.strip_prefix("LUT:") {
            let p: Vec<&str> = h.split_whitespace().collect();
            if p.len() == 2 {
                declared_len = p[1].parse().unwrap_or(0);
            }
            continue;
        }
        let v: Result<Vec<f32>, _> = line.split_whitespace().map(|t| t.parse::<f32>()).collect();
        let v = v.map_err(|_| LutError::Parse {
            line: i + 1,
            msg: "not a number".into(),
        })?;
        let row = match v.len() {
            1 => [v[0]; 3],
            3 => [v[0], v[1], v[2]],
            n => {
                return Err(LutError::Parse {
                    line: i + 1,
                    msg: format!("expected 1 or 3 values, found {n}"),
                })
            }
        };
        max_val = max_val.max(row[0]).max(row[1]).max(row[2]);
        rows.push(row);
    }
    if rows.len() < 2 {
        return Err(LutError::Empty);
    }
    // Some writers list the channels one after another (all R, then all G,
    // then all B) as single values: 3 x declared length.
    if declared_len > 0 && rows.len() == declared_len * 3 {
        let n = declared_len;
        let merged: Vec<[f32; 3]> = (0..n)
            .map(|k| [rows[k][0], rows[n + k][0], rows[2 * n + k][0]])
            .collect();
        rows = merged;
    }
    // Integer tables: scale by the output bit depth guessed from the max.
    let scale = if max_val <= 1.0 {
        1.0
    } else if max_val <= 1023.0 {
        1023.0
    } else if max_val <= 4095.0 {
        4095.0
    } else {
        65535.0
    };
    for r in rows.iter_mut() {
        for c in r.iter_mut() {
            *c /= scale;
        }
    }
    Ok(expand_1d(String::new(), &rows, [0.0; 3], [1.0; 3]))
}

fn interp_1d(table: &[[f32; 3]], ch: usize, x: f32) -> f32 {
    let n = table.len();
    let pos = x.clamp(0.0, 1.0) * (n - 1) as f32;
    let i = (pos.floor() as usize).min(n - 2);
    let t = pos - i as f32;
    table[i][ch] * (1.0 - t) + table[i + 1][ch] * t
}

fn expand_1d(title: String, table: &[[f32; 3]], dmin: [f32; 3], dmax: [f32; 3]) -> Lut3d {
    let n = EXPAND_1D_TO;
    let mut data = Vec::with_capacity(n * n * n);
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                let f = |i: usize| i as f32 / (n - 1) as f32;
                data.push([
                    interp_1d(table, 0, f(r)),
                    interp_1d(table, 1, f(g)),
                    interp_1d(table, 2, f(b)),
                ]);
            }
        }
    }
    Lut3d {
        title,
        size: n,
        data,
        domain_min: dmin,
        domain_max: dmax,
        alpha: None,
    }
}

impl Lut3d {
    pub fn identity(size: usize) -> Lut3d {
        let mut data = Vec::with_capacity(size * size * size);
        let s = (size - 1) as f32;
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    data.push([r as f32 / s, g as f32 / s, b as f32 / s]);
                }
            }
        }
        Lut3d {
            title: "Identity".into(),
            size,
            data,
            domain_min: [0.0; 3],
            domain_max: [1.0; 3],
            alpha: None,
        }
    }

    #[inline]
    fn at(&self, r: usize, g: usize, b: usize) -> [f32; 3] {
        self.data[r + g * self.size + b * self.size * self.size]
    }

    /// Trilinear lookup. Same math as the GPU shader.
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let o = self.apply_rgba(rgb);
        [o[0], o[1], o[2]]
    }

    /// `apply` with the table's opacity as the fourth value.
    pub fn apply_rgba(&self, rgb: [f32; 3]) -> [f32; 4] {
        let n = self.size;
        let s = (n - 1) as f32;
        let mut p = [0f32; 3];
        for c in 0..3 {
            let span = (self.domain_max[c] - self.domain_min[c]).max(1e-6);
            p[c] = ((rgb[c] - self.domain_min[c]) / span).clamp(0.0, 1.0) * s;
        }
        let i0 = p.map(|v| (v.floor() as usize).min(n - 2));
        let t = [
            p[0] - i0[0] as f32,
            p[1] - i0[1] as f32,
            p[2] - i0[2] as f32,
        ];
        let mut out = [0f32; 4];
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    let w = (if dx == 1 { t[0] } else { 1.0 - t[0] })
                        * (if dy == 1 { t[1] } else { 1.0 - t[1] })
                        * (if dz == 1 { t[2] } else { 1.0 - t[2] });
                    let (x, y, z) = (i0[0] + dx, i0[1] + dy, i0[2] + dz);
                    let v = self.at(x, y, z);
                    out[3] += w * self
                        .alpha
                        .as_ref()
                        .map_or(1.0, |a| a[x + y * n + z * n * n]);
                    out[0] += v[0] * w;
                    out[1] += v[1] * w;
                    out[2] += v[2] * w;
                }
            }
        }
        out
    }

    /// The table as a 2D atlas for the GPU: width = size*size, height = size.
    /// Blue picks the tile, red runs across a tile, green runs down.
    /// RGBA half-float-friendly f32 values, row-major.
    pub fn atlas_rgba(&self) -> (usize, usize, Vec<f32>) {
        let n = self.size;
        let (w, h) = (n * n, n);
        let mut px = vec![0f32; w * h * 4];
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    let v = self.at(r, g, b);
                    let x = b * n + r;
                    let y = g;
                    let o = (y * w + x) * 4;
                    px[o] = v[0];
                    px[o + 1] = v[1];
                    px[o + 2] = v[2];
                    px[o + 3] = self
                        .alpha
                        .as_ref()
                        .map_or(1.0, |a| a[r + g * n + b * n * n]);
                }
            }
        }
        (w, h, px)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube_text(size: usize, f: impl Fn([f32; 3]) -> [f32; 3]) -> String {
        let mut s = format!("TITLE \"t\"\n# comment\nLUT_3D_SIZE {size}\n");
        let m = (size - 1) as f32;
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    let o = f([r as f32 / m, g as f32 / m, b as f32 / m]);
                    s.push_str(&format!("{} {} {}\n", o[0], o[1], o[2]));
                }
            }
        }
        s
    }

    #[test]
    fn identity_cube_is_identity() {
        let l = parse_cube(&cube_text(17, |c| c)).unwrap();
        assert_eq!(l.size, 17);
        assert_eq!(l.title, "t");
        for v in [[0.1, 0.5, 0.9], [0.0, 1.0, 0.33], [0.77, 0.2, 0.6]] {
            let o = l.apply(v);
            for c in 0..3 {
                assert!((o[c] - v[c]).abs() < 1e-5, "{v:?} -> {o:?}");
            }
        }
    }

    #[test]
    fn channel_order_red_fastest() {
        // Swap red and blue; a wrong index order would show up here.
        let l = parse_cube(&cube_text(9, |c| [c[2], c[1], c[0]])).unwrap();
        let o = l.apply([1.0, 0.5, 0.0]);
        assert!((o[0] - 0.0).abs() < 1e-5 && (o[2] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn wrong_row_count_is_reported() {
        let mut t = cube_text(5, |c| c);
        t.push_str("0 0 0\n");
        assert_eq!(
            parse_cube(&t).unwrap_err(),
            LutError::WrongCount {
                expected: 125,
                found: 126
            }
        );
    }

    #[test]
    fn cube_1d_expands() {
        let t = "LUT_1D_SIZE 3\n0 0 0\n0.25 0.25 0.25\n1 1 1\n";
        let l = parse_cube(t).unwrap();
        let o = l.apply([0.5, 0.5, 0.5]);
        assert!((o[0] - 0.25).abs() < 1e-4);
    }

    #[test]
    fn discreet_lut_integer_table() {
        let mut t = String::from("LUT: 3 1024\n");
        for i in 0..1024 {
            t.push_str(&format!("{i} {i} {i}\n"));
        }
        let l = parse_lut(&t).unwrap();
        let o = l.apply([0.4, 0.6, 0.8]);
        assert!((o[0] - 0.4).abs() < 2e-3 && (o[2] - 0.8).abs() < 2e-3);
    }

    #[test]
    fn lut_with_cube_syntax() {
        let l = parse_lut(&cube_text(5, |c| c)).unwrap();
        assert_eq!(l.size, 5);
    }

    #[test]
    fn domain_is_respected() {
        let t = "LUT_3D_SIZE 2\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 2 2 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
        let l = parse_cube(t).unwrap();
        let o = l.apply([1.0, 1.0, 1.0]);
        assert!((o[0] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn atlas_matches_lookup() {
        let l = parse_cube(&cube_text(5, |c| [c[0] * 0.5, c[1], 1.0 - c[2]])).unwrap();
        let (w, h, px) = l.atlas_rgba();
        assert_eq!((w, h), (25, 5));
        // r=4,g=2,b=3 -> x = 3*5+4 = 19, y = 2
        let o = (2 * w + 19) * 4;
        let v = l.apply([1.0, 0.5, 0.75]);
        assert!((px[o] - v[0]).abs() < 1e-5 && (px[o + 2] - v[2]).abs() < 1e-5);
    }
}
