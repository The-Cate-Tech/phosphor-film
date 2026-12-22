// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! RAW photos (RW2, DNG, ARW, CR2, CR3, NEF, RAF, ORF, PEF...). Cameras put a
//! finished JPEG inside the RAW file; on a Lumix S5II, S5IIX and S1II it is
//! full size (6000x4000) with the camera's own colour. Film uses that one.
//! No RAW decoder, nothing converted by hand, and the RAW isn't touched. To
//! develop the RAW itself, use Phosphor Photo and bring in the result.

use std::path::{Path, PathBuf};

pub const RAW_EXTS: &[&str] = &[
    "rw2", "raw", "dng", "arw", "cr2", "cr3", "nef", "nrw", "raf", "orf", "pef", "srw", "rwl",
];

pub fn is_raw(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RAW_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// A JPEG starting at `i`: (width, height, end). None if it isn't a whole,
/// ordinary (lossy) one; RAW data itself is often lossless JPEG.
fn jpeg_at(d: &[u8], i: usize) -> Option<(u32, u32, usize)> {
    let be = |p: usize| Some(u16::from_be_bytes([*d.get(p)?, *d.get(p + 1)?]) as usize);
    let mut p = i + 2;
    let mut size = None;
    loop {
        if *d.get(p)? != 0xFF {
            return None;
        }
        let m = *d.get(p + 1)?;
        match m {
            0xFF => p += 1,
            0xD9 => return size.map(|(w, h)| (w, h, p + 2)),
            0x01 | 0xD0..=0xD8 => p += 2,
            0xC0..=0xC2 => {
                size = Some((be(p + 7)? as u32, be(p + 5)? as u32));
                p += 2 + be(p + 2)?;
            }
            // Lossless and other odd kinds.
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return None,
            0xDA => {
                size?;
                p += 2 + be(p + 2)?;
                // Picture data: runs to the next real marker.
                loop {
                    let n = d.get(p..)?.iter().position(|b| *b == 0xFF)?;
                    p += n;
                    match *d.get(p + 1)? {
                        0x00 | 0xD0..=0xD7 => p += 2,
                        0xFF => p += 1,
                        _ => break,
                    }
                }
            }
            _ => {
                let len = be(p + 2)?;
                if len < 2 {
                    return None;
                }
                p += 2 + len;
            }
        }
    }
}

/// The biggest picture inside a RAW file.
pub fn embedded_jpeg(d: &[u8]) -> Option<(u32, u32, &[u8])> {
    let mut best: Option<(u32, u32, usize, usize)> = None;
    let mut i = 0;
    while let Some(n) = d[i..].iter().position(|b| *b == 0xFF) {
        i += n;
        if i + 3 > d.len() {
            break;
        }
        if d[i + 1] == 0xD8 && d[i + 2] == 0xFF {
            if let Some((w, h, end)) = jpeg_at(d, i) {
                let area = |w: u32, h: u32| w as u64 * h as u64;
                if best.is_none_or(|b| area(w, h) > area(b.0, b.1)) {
                    best = Some((w, h, i, end));
                }
            }
        }
        i += 1;
    }
    best.filter(|b| b.0 >= 320 && b.1 >= 200)
        .map(|(w, h, a, b)| (w, h, &d[a..b]))
}

fn cache_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("phosphor-film/raw")
}

/// The picture to show for a RAW file, taken out once and kept in the cache.
pub fn picture_of(raw: &Path) -> Result<PathBuf, String> {
    use std::hash::{Hash, Hasher};
    let meta = std::fs::metadata(raw).map_err(|e| e.to_string())?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::path::absolute(raw).unwrap_or(raw.into()).hash(&mut h);
    (meta.len(), meta.modified().ok()).hash(&mut h);
    let out = cache_dir().join(format!("{:016x}.jpg", h.finish()));
    if out.is_file() {
        return Ok(out);
    }
    let d = std::fs::read(raw).map_err(|e| e.to_string())?;
    let (_, _, jpg) = embedded_jpeg(&d).ok_or(
        "this RAW file has no finished picture inside. Open it in Phosphor Photo and export a JPEG or TIFF",
    )?;
    std::fs::create_dir_all(cache_dir()).map_err(|e| e.to_string())?;
    let tmp = out.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, jpg).map_err(|e| e.to_string())?;
    std::fs::rename(tmp, &out).map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JPEG skeleton: enough structure for the scanner.
    fn fake(w: u16, h: u16, sof: u8, app: &[u8]) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8, 0xFF, 0xE1];
        v.extend(((app.len() + 2) as u16).to_be_bytes());
        v.extend(app);
        v.extend([0xFF, sof, 0, 8, 8]);
        v.extend(h.to_be_bytes());
        v.extend(w.to_be_bytes());
        v.push(3);
        v.extend([
            0xFF, 0xDA, 0, 2, 1, 2, 0xFF, 0x00, 7, 0xFF, 0xD3, 9, 0xFF, 0xD9,
        ]);
        v
    }

    #[test]
    fn picks_the_big_picture_not_thumbnails_or_raw_data() {
        let thumb = fake(320, 240, 0xC0, b"x");
        let big = fake(6000, 4000, 0xC0, &thumb); // thumbnail inside its EXIF
        let lossless = fake(6072, 4044, 0xC3, b"raw");
        let mut file = b"IIU\0junk\xFF\xD8\xFF".to_vec();
        for p in [&thumb, &lossless, &big, &thumb] {
            file.extend(p.iter());
            file.extend([0u8; 16]);
        }
        let (w, h, d) = embedded_jpeg(&file).unwrap();
        assert_eq!((w, h), (6000, 4000));
        assert_eq!(d, &big[..]);
    }

    #[test]
    fn broken_files_are_refused_not_read_past_the_end() {
        let big = fake(6000, 4000, 0xC0, b"x");
        for n in 0..big.len() {
            assert!(embedded_jpeg(&big[..n]).is_none(), "{n}");
        }
        assert!(embedded_jpeg(&[0xFF; 4096]).is_none());
        assert!(embedded_jpeg(&[]).is_none());
    }
}
