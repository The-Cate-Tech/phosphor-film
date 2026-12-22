// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The assistant with a real model: set FILM_TEST_GGUF to a small chat
//! model. Skipped otherwise (docs/TESTING.md).

use phosphor_film::brain::{Brain, Turn};
use phosphor_film::project::{Clip, ClipKind, Project, TrackRef};
use phosphor_film::{commands, edit, engines};

#[test]
fn loads_answers_and_leaves_nothing_running() {
    let Ok(model) = std::env::var("FILM_TEST_GGUF") else {
        eprintln!("skipped: FILM_TEST_GGUF isn't set");
        return;
    };
    let exe = engines::llama_server().expect("no llama-server found");
    assert!(Brain::load(&exe, "/etc/hostname".as_ref()).is_err());
    let b = Brain::load(&exe, model.as_ref()).unwrap();
    let pid = b.pid();
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap();
    assert!(
        !String::from_utf8_lossy(&cmdline).contains("api-key"),
        "key shows in ps"
    );
    let mut p = Project::default();
    for i in 0..3 {
        let kind = ClipKind::Media {
            path: format!("/v/scene{i}.mov"),
            has_video: true,
            has_audio: true,
            src_w: 1920,
            src_h: 1080,
            src_duration: 10.0,
        };
        edit::add_clip(
            &mut p,
            TrackRef::Video,
            Clip::new(kind, 0.0, 10.0),
            i as f64 * 10.0,
        );
    }
    let mut useful = 0;
    for q in [
        "Close the gaps please.",
        "Play 3 to 5 seconds at half speed.",
        "Add a title over the picture that says Hello.",
        "Give me two ideas for a film about my dog.",
    ] {
        let a = b
            .ask(
                &p,
                1.0,
                &[Turn {
                    user: true,
                    text: q.into(),
                }],
                None,
            )
            .unwrap();
        eprintln!(
            "Q {q}\nA {} \n  {:?} dropped {}",
            a.say,
            a.proposals.iter().map(|c| c.describe()).collect::<Vec<_>>(),
            a.dropped
        );
        for c in &a.proposals {
            let mut q = p.clone();
            // Whatever it says, applying it must not panic or break the film.
            if let Some(Ok(_)) = commands::apply(&mut q, c, 1.0) {
                useful += 1;
            }
            edit::normalize(&mut q);
            assert!(q.duration().is_finite());
        }
    }
    eprintln!("{useful} proposals could be applied");
    drop(b);
    assert!(
        !std::path::Path::new(&format!("/proc/{pid}")).exists(),
        "the engine is still running"
    );
}
