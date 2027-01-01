// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2027 Dennis Walter Godowsky
//! Scopes: what the picture really holds, whatever the screen and the room
//! make it look like. A histogram (how much of the picture is at each
//! brightness) and a waveform (the same, column by column across the frame).

/// How bright a colour is to the eye, 0..=255 (Rec.709 weights).
pub fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((r as u32 * 2126 + g as u32 * 7152 + b as u32 * 722 + 5000) / 10000) as u8
}

/// Counts per level for red, green, blue and brightness.
pub fn histogram(rgb: &[u8]) -> [[u32; 256]; 4] {
    let mut h = [[0u32; 256]; 4];
    for p in rgb.chunks_exact(3) {
        h[0][p[0] as usize] += 1;
        h[1][p[1] as usize] += 1;
        h[2][p[2] as usize] += 1;
        h[3][luma(p[0], p[1], p[2]) as usize] += 1;
    }
    h
}

/// Brightness waveform: `cols` columns across the picture, each with a count
/// per level (0 = black at index 0).
pub fn waveform(rgb: &[u8], w: usize, h: usize, cols: usize) -> Vec<[u16; 256]> {
    let mut out = vec![[0u16; 256]; cols.max(1)];
    if w == 0 || h == 0 || rgb.len() < w * h * 3 {
        return out;
    }
    let cols = out.len();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 3;
            let c = x * cols / w;
            let l = luma(rgb[i], rgb[i + 1], rgb[i + 2]) as usize;
            out[c][l] = out[c][l].saturating_add(1);
        }
    }
    out
}

/// What a newcomer needs to hear about the exposure, if anything.
pub fn advice(h: &[[u32; 256]; 4]) -> Option<&'static str> {
    let total: u32 = h[3].iter().sum();
    if total == 0 {
        return None;
    }
    let share =
        |r: std::ops::RangeInclusive<usize>| h[3][r].iter().sum::<u32>() as f64 / total as f64;
    let (dark, bright) = (share(0..=3), share(252..=255));
    let spread = (0..256).filter(|i| h[3][*i] as f64 / total as f64 > 0.0005);
    let (lo, hi) = (
        spread.clone().min().unwrap_or(0),
        spread.max().unwrap_or(255),
    );
    if bright > 0.05 {
        Some("Bright parts are pure white and have lost their detail. Lower Highlights or Brightness.")
    } else if dark > 0.25 {
        Some("A lot of the picture is pure black. Raise Shadows or Brightness.")
    } else if lo > 20 && hi < 215 && hi - lo < 150 {
        Some("The picture is flat and grey. If it was filmed in a log mode, pick it under Look: Filmed in. If not, add Contrast.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(v: u8, n: usize) -> Vec<u8> {
        vec![v; n * 3]
    }

    #[test]
    fn brightness_is_weighted_like_the_eye() {
        assert_eq!(luma(255, 255, 255), 255);
        assert_eq!(luma(0, 0, 0), 0);
        assert!(luma(0, 255, 0) > luma(255, 0, 0) && luma(255, 0, 0) > luma(0, 0, 255));
    }

    #[test]
    fn histogram_counts_every_pixel() {
        let mut px = flat(10, 5);
        px.extend([255, 0, 0]);
        let h = histogram(&px);
        assert_eq!(h[0][10], 5);
        assert_eq!(h[0][255], 1);
        assert_eq!(h[1][0], 1);
        assert_eq!(h[3].iter().sum::<u32>(), 6);
    }

    #[test]
    fn waveform_keeps_left_and_right_apart() {
        // Left half black, right half white, 8x2.
        let mut px = Vec::new();
        for _ in 0..2 {
            for x in 0..8 {
                px.extend(if x < 4 { [0u8; 3] } else { [255u8; 3] });
            }
        }
        let w = waveform(&px, 8, 2, 4);
        assert_eq!((w[0][0], w[1][0], w[2][255], w[3][255]), (4, 4, 4, 4));
        assert_eq!(w[0][255] + w[3][0], 0);
        assert_eq!(waveform(&px, 0, 0, 4).len(), 4);
    }

    #[test]
    fn says_what_is_wrong_in_plain_words() {
        assert!(advice(&histogram(&flat(255, 100)))
            .unwrap()
            .contains("white"));
        assert!(advice(&histogram(&flat(0, 100))).unwrap().contains("black"));
        // Log footage: everything between dark grey and light grey.
        let log: Vec<u8> = (0..300).flat_map(|i| [(70 + i % 90) as u8; 3]).collect();
        assert!(advice(&histogram(&log)).unwrap().contains("log"));
        // A full range picture needs no advice.
        let full: Vec<u8> = (0..2560).flat_map(|i| [(8 + (i % 240)) as u8; 3]).collect();
        assert_eq!(advice(&histogram(&full)), None);
        assert_eq!(advice(&histogram(&[])), None);
    }
}
