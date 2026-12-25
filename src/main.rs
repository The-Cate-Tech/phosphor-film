// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! phosphor-film — start the editor, or use it from the terminal:
//!
//!   phosphor-film [FILE]              open a project, or start with a video
//!   phosphor-film --check-codecs      what this machine can decode/encode
//!   phosphor-film --cmd '<json>'      send one command to a running Film
//!   phosphor-film --list-commands     the commands Phosphor can send
//!   phosphor-film --export P.pfilm PRESET OUT   export without the window
//!                 PRESET: bluray-player[-25|-50|-100], bluray-archive[-25|-50|-100],
//!                         jellyfin-hevc, jellyfin-h264, mp4, avi, gif,
//!                         wav, flac, mp3, m4a, opus
//!                 then, if wanted: SIZE (480p 720p 1080p 1440p 4k 6k film) and FPS (24, 23.976, 30...)
//!   phosphor-film --list-capture-devices   capture cards, cameras, mics and their modes
//!   phosphor-film --selftest          check the GPU grade and the engine
//!   phosphor-film --version

use phosphor_film::{codecs, commands, export, gstplugin, project, timeline};
use std::process::ExitCode;

fn init() -> Result<(), String> {
    gstplugin::add_local_plugin_paths();
    gst::init().map_err(|e| format!("GStreamer: {e}"))?;
    ges::init().map_err(|e| {
        format!(
            "GStreamer Editing Services is missing ({e}). On Rocky/RHEL run scripts/build-ges.sh; \
             elsewhere install your distribution's GES package (see docs/BUILDING.md)."
        )
    })?;
    gstplugin::register().map_err(|e| format!("couldn't register Film's elements: {e}"))?;
    Ok(())
}

fn parse_preset(s: &str) -> Option<export::Preset> {
    use export::{Disc, Preset, SoundFormat};
    let disc = |s: &str| match s.rsplit('-').next() {
        Some("25") => Disc::Bd25,
        Some("100") => Disc::Bd100,
        _ => Disc::Bd50,
    };
    Some(match s {
        x if x.starts_with("bluray-player") => Preset::BluRayPlayer { disc: disc(x) },
        x if x.starts_with("bluray-archive") => Preset::BluRayArchive { disc: disc(x) },
        "jellyfin-hevc" | "jellyfin" => Preset::Jellyfin { hevc: true },
        "jellyfin-h264" => Preset::Jellyfin { hevc: false },
        "mp4" | "youtube" | "x" => Preset::Web,
        "avi" => Preset::Avi,
        "gif" => Preset::Gif,
        "wav" => Preset::Sound {
            format: SoundFormat::Wav,
        },
        "flac" => Preset::Sound {
            format: SoundFormat::Flac,
        },
        "mp3" => Preset::Sound {
            format: SoundFormat::Mp3,
        },
        "m4a" => Preset::Sound {
            format: SoundFormat::M4a,
        },
        "opus" => Preset::Sound {
            format: SoundFormat::Opus,
        },
        _ => return None,
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fail = |m: String| {
        eprintln!("phosphor-film: {m}");
        ExitCode::FAILURE
    };
    match args.first().map(|s| s.as_str()) {
        Some("--version") | Some("-V") => {
            println!("Phosphor Film {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help") | Some("-h") => {
            println!(
                "{}",
                include_str!("main.rs")
                    .lines()
                    .skip(3)
                    .take(15)
                    .map(|l| l.trim_start_matches("//!"))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            ExitCode::SUCCESS
        }
        Some("--list-commands") => {
            for (n, d, e) in commands::catalogue() {
                println!("{n:<14} {d}\n               {e}");
            }
            ExitCode::SUCCESS
        }
        Some("--cmd") => {
            let Some(json) = args.get(1) else {
                return fail("--cmd needs a JSON command".into());
            };
            match commands::send(json) {
                Ok(r) => {
                    println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
                    if r.ok {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    }
                }
                Err(e) => fail(e),
            }
        }
        Some("--check-codecs") => {
            if let Err(e) = init() {
                return fail(e);
            }
            print!("{}", codecs::report());
            ExitCode::SUCCESS
        }
        Some("--list-capture-devices") => {
            if let Err(e) = init() {
                return fail(e);
            }
            print!("{}", phosphor_film::capture::report());
            ExitCode::SUCCESS
        }
        Some("--selftest") => {
            if let Err(e) = init() {
                return fail(e);
            }
            println!("GStreamer: {}", gst::version_string());
            println!(
                "GPU grade (OpenGL): {}",
                if gstplugin::gpu_grade_works() {
                    "works"
                } else {
                    "not available, CPU fallback"
                }
            );
            for n in [
                "nvh264dec",
                "nvh265dec",
                "vah264dec",
                "vah265dec",
                "avdec_h264",
                "avdec_h265",
                "avdec_prores",
                "nlecomposition",
            ] {
                println!(
                    "  {n:<16} {}",
                    if codecs::element_exists(n) {
                        "yes"
                    } else {
                        "no"
                    }
                );
            }
            if codecs::gpu_encoders().is_empty() {
                println!("Graphics card encoding: none here, exports use the processor");
            }
            for (n, r) in codecs::gpu_encoders() {
                match r {
                    Ok(()) => println!("  {n:<16} works (made a real test video)"),
                    Err(e) => println!("  {n:<16} DOESN'T WORK, exports use the processor: {e}"),
                }
            }
            ExitCode::SUCCESS
        }
        Some("--export") => {
            if args.len() < 4 {
                return fail("usage: --export PROJECT.pfilm PRESET OUTPUT".into());
            }
            if let Err(e) = init() {
                return fail(e);
            }
            let p = match project::Project::load(std::path::Path::new(&args[1])) {
                Ok(p) => p,
                Err(e) => return fail(e),
            };
            let Some(preset) = parse_preset(&args[2]) else {
                return fail(format!("unknown preset {}", args[2]));
            };
            codecs::set_gpu_decode(true);
            let mut o = export::Options::new(preset);
            match args.get(4).map(|s| s.as_str()) {
                None => {}
                Some("film") => o.size = None,
                Some(s) => match export::Size::from_id(s) {
                    Some(z) => o.size = Some(z),
                    None => return fail(format!("unknown size {s} (try 1080p, 4k or film)")),
                },
            }
            if let Some(f) = args.get(5) {
                match f.parse::<f64>() {
                    Ok(v) if v > 0.0 => o.fps = Some(phosphor_film::ui::fps_fraction(v)),
                    _ => return fail(format!("{f} isn't a frame rate")),
                }
            }
            let plan = match export::plan_with(&o, &p, &codecs::available_factories()) {
                Ok(pl) => pl,
                Err(e) => return fail(e),
            };
            for n in &plan.notes {
                eprintln!("note: {n}");
            }
            eprintln!(
                "{}x{} via {} ({})",
                plan.width,
                plan.height,
                plan.video_factory,
                if plan.uses_gpu { "GPU" } else { "CPU" }
            );
            let gpu = gstplugin::gpu_grade_works();
            match timeline::render_blocking(&p, &plan, std::path::Path::new(&args[3]), gpu, |f| {
                eprint!("\r{:5.1}%", f * 100.0)
            }) {
                Ok(()) => {
                    eprintln!("\ndone: {}", args[3]);
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        _ => {
            if let Err(e) = init() {
                return fail(e);
            }
            let code = phosphor_film::ui::run_with(args.first().map(std::path::PathBuf::from));
            if code == gtk::glib::ExitCode::SUCCESS {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
