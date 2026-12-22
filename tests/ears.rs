// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Captions by ear with whatever speech engines this machine has. Needs a
//! recording of speech: set FILM_TEST_SPEECH to a file and FILM_TEST_WORDS
//! to a word said in it. Skipped otherwise (docs/TESTING.md).

use phosphor_film::project::{Clip, ClipKind, Project, TrackRef};
use phosphor_film::{ears, edit, engines, gstplugin, media};

#[test]
fn hears_words_at_their_place_in_the_film() {
    let (Ok(file), Ok(word)) = (
        std::env::var("FILM_TEST_SPEECH"),
        std::env::var("FILM_TEST_WORDS"),
    ) else {
        eprintln!("skipped: FILM_TEST_SPEECH isn't set");
        return;
    };
    gst::init().unwrap();
    ges::init().unwrap();
    gstplugin::register().unwrap();
    let len = media::probe(file.as_ref()).unwrap().duration;
    let mut p = Project::default();
    let kind = ClipKind::Media {
        path: file,
        has_video: false,
        has_audio: true,
        src_w: 0,
        src_h: 0,
        src_duration: len,
    };
    // Five seconds of nothing first: captions must land after it.
    edit::add_clip(&mut p, TrackRef::Audio(0), Clip::new(kind, 5.0, len), 5.0);
    let found = engines::ears(None);
    assert!(!found.is_empty(), "no speech engine found");
    for e in found {
        let mut last = 0.0;
        let c = ears::listen(&p, &e, "en", &Default::default(), |f, _| {
            assert!(f >= last - 1e-9, "progress went backwards");
            last = f;
        })
        .unwrap_or_else(|m| panic!("{}: {m}", e.label()));
        eprintln!("{}: {c:#?}", e.label());
        assert!(c.iter().all(|c| c.start >= 4.5), "{}", e.label());
        assert!(
            c.iter().any(|c| c.text.to_lowercase().contains(&word)),
            "{}",
            e.label()
        );
    }
}
