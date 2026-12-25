// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Opening files from several threads at once. GES counts a finished file
//! for the thread that notices it, not the one that asked, and then ends the
//! program over a count below zero. The 0.2.1 release build hit it on Petra.

use phosphor_film::project::{Clip, ClipKind, Project, TrackRef};
use phosphor_film::{edit, gstplugin, timeline};
use std::path::Path;

/// A tenth of a second of silence.
fn write(f: &Path) {
    let data = vec![0u8; 9600];
    let mut w = b"RIFF".to_vec();
    w.extend((36 + data.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    w.extend(48000u32.to_le_bytes());
    w.extend(96000u32.to_le_bytes());
    w.extend(b"\x02\0\x10\0data");
    w.extend((data.len() as u32).to_le_bytes());
    w.extend(data);
    std::fs::write(f, w).unwrap();
}

fn open(f: &Path) {
    let mut p = Project::default();
    let c = Clip {
        id: 0,
        kind: ClipKind::Media {
            path: f.display().to_string(),
            has_video: false,
            has_audio: true,
            src_w: 0,
            src_h: 0,
            src_duration: 0.1,
        },
        start: 0.0,
        inpoint: 0.0,
        duration: 0.1,
        grade: Default::default(),
        desqueeze: Default::default(),
        volume: 1.0,
        muted: false,
        fx: Default::default(),
    };
    edit::add_clip(&mut p, TrackRef::Audio(0), c, 0.0);
    let mut e = timeline::Engine::new(false).unwrap();
    e.rebuild(&p).unwrap();
    assert!(e.skipped.is_empty(), "{:?}", e.skipped);
}

#[test]
fn files_open_from_many_threads_at_once() {
    gst::init().unwrap();
    if ges::init().is_err() || gstplugin::register().is_err() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let jobs: Vec<_> = (0..6)
        .map(|t| {
            let dir = d.path().to_path_buf();
            std::thread::spawn(move || {
                for i in 0..25 {
                    let f = dir.join(format!("{t}-{i}.wav"));
                    write(&f);
                    open(&f);
                    // GES tidies up a second later; be there for some of it.
                    if i % 8 == 7 {
                        std::thread::sleep(std::time::Duration::from_millis(400));
                    }
                }
            })
        })
        .collect();
    for j in jobs {
        j.join().unwrap();
    }
}
