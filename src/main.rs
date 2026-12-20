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
//!                         jellyfin-hevc, jellyfin-h264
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
    use export::{Disc, Preset};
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
                    .take(12)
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
                "nvh264enc",
                "nvh265enc",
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
            let plan = match export::plan(
                preset,
                p.duration(),
                p.canvas.width,
                p.canvas.height,
                &codecs::available_factories(),
            ) {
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
