// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! RAW stills from real cameras: put some in a folder and point
//! FILM_TEST_RAWS at it (docs/TESTING.md says where to get them).

use phosphor_film::media;

#[test]
fn real_raw_files_become_pictures() {
    let Ok(dir) = std::env::var("FILM_TEST_RAWS") else {
        eprintln!("skipped: FILM_TEST_RAWS isn't set");
        return;
    };
    gst::init().unwrap();
    let mut n = 0;
    for f in std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()) {
        if !phosphor_film::stills::is_raw(&f) {
            continue;
        }
        n += 1;
        match media::probe(&f) {
            Ok(i) => {
                let v = i.video.expect("a picture");
                let s = media::frame_at(&f, 0.0, 64).unwrap();
                let (lo, hi) = s
                    .rgb
                    .iter()
                    .fold((255u8, 0u8), |(l, h), v| (l.min(*v), h.max(*v)));
                eprintln!(
                    "{:<14} {}x{} image={} range {lo}..{hi}",
                    f.file_name().unwrap().to_string_lossy(),
                    v.width,
                    v.height,
                    i.is_image
                );
                assert!(i.is_image);
                assert!(hi - lo > 30, "{f:?} looks blank");
            }
            Err(e) => {
                eprintln!("{:<14} {e}", f.file_name().unwrap().to_string_lossy());
                assert!(e.contains("Phosphor Photo"), "{f:?}: {e}");
            }
        }
    }
    assert!(n > 0, "no RAW files in that folder");
}
