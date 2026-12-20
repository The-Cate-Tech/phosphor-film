<p align="center"><img src="data/icons/hicolor/256x256/apps/io.github.the_cate_tech.PhosphorFilm.png" width="128" alt="Phosphor Film icon"></p>

# Phosphor Film

A beginner-first video editor for Linux, from the Phosphor suite (Cate-Tech).
Bare bones on purpose: easy steps, real camera files, GPU preview, and
nothing ever leaves your machine. First target camera: **Lumix S5II / S5IIX**.

> Status: **0.1.0, first public build.** All tests pass on Rocky Linux 10.3,
> Fedora 43, Arch and Debian 13 in clean containers (see
> [docs/TESTING.md](docs/TESTING.md)). Not yet run on a real NVIDIA
> desktop session; that's the next step.

## What it does

| | |
|---|---|
| **Edit** | Drag files onto the timeline. Drag across it to pick a range, then Cut, Copy, Paste (at the playhead) or Delete. Edits act on every track so sound stays in sync; "Only this track" leaves a gap instead. Undo/redo. |
| **Scrub** | Click or drag the ruler. Preview runs through the GPU (GStreamer GL sink, NVDEC decode where the card supports the format). |
| **Sound** | Camera sound plus up to 4 extra tracks. **Sync to camera sound** finds the clap (or any sharp sound) in both and lines them up, with a confidence score. |
| **Look** | .cube and .lut files (e.g. Panasonic V-Log → V-709), LUT strength, white balance (temperature, tint), brightness, shadows, highlights. Runs on the GPU, CPU fallback. |
| **Anamorphic** | Desqueeze for Full frame and Super 35 footage and lenses, any factor 1.01–3.00×, crop to 2.39/2.40/1.85…, trim dark corners, save odd lenses as "My lenses". The film takes the desqueezed shape by itself, 4:3/open-gate clips prompt for the lens, and exports can keep the recorded pixels with an aspect flag. |
| **Pictures** | Right-click → *Add clip/image…*: a gap opens and the picture fills it. Drag its glowing right edge to make it show longer. Drag-and-drop works too. |
| **Titles** | Title cards and rolling credits in any installed font, colours, alignment, animations (fade, rise, drift, drop). |
| **Capture** | Record from an HDMI capture card with sound; the picture is desqueezed live and the take lands on the timeline ready to edit. [docs/CAPTURE.md](docs/CAPTURE.md) |
| **Narration** | Press record: Film plays and records your mic, with a live meter and waveform under the audio tracks. The take lands on the Narration track where it started. |
| **Export** | *Blu-ray player ready* (1080p H.264, AC-3, ≤40 Mbit/s, sized for BD-25/50/100), *Blu-ray archive* (full-res HEVC 10-bit filling the disc), *Jellyfin* (HEVC 10-bit or H.264, constant quality). NVENC when available. |
| **Phosphor link** | Off by default. When on, Phosphor or a local GGUF model can send simple JSON commands ("cut 10 to 14", "animate the title"). [docs/COMMANDS.md](docs/COMMANDS.md) |

## Install

**AppImage** (Releases): download, `chmod +x`, run. Uses your system's GTK 4,
libadwaita and GStreamer, so codecs are whatever you chose to install.
On Rocky/RHEL 10 run `scripts/build-ges.sh` once first (EL10 doesn't package
GStreamer Editing Services). Details: [docs/BUILDING.md](docs/BUILDING.md).

**Flatpak** (Releases, `phosphor-film.flatpak`): `flatpak install --user phosphor-film.flatpak`.

**From source:** [docs/BUILDING.md](docs/BUILDING.md).

### Codecs (read this)

Phosphor Film ships **no patented codecs**. The S5II's H.264/HEVC files need
your distribution's (or RPM Fusion's) FFmpeg-based GStreamer plugin. Open
**Codecs** in the app for a check of your machine and, after a notice you
have to open on purpose, the exact commands for your distribution. Film
never runs them for you. Why: [docs/CODECS.md](docs/CODECS.md).

## Terminal

```
phosphor-film [project.pfilm | clip.MOV]
phosphor-film --check-codecs
phosphor-film --selftest
phosphor-film --export film.pfilm jellyfin-hevc film.mkv
phosphor-film --list-commands
phosphor-film --cmd '{"cmd":"status"}'
```

## Docs

| | |
|---|---|
| [ROADMAP](docs/ROADMAP.md) | Where this goes, version by version |
| [DECISIONS](docs/DECISIONS.md) | Every design choice and why |
| [CODECS](docs/CODECS.md) | S5II/S5IIX formats, what decodes where, legal notes |
| [DESQUEEZE](docs/DESQUEEZE.md) | Anamorphic maths, S35 vs FF |
| [CAPTURE](docs/CAPTURE.md) | Recording from a capture card |
| [AUDIO-SYNC](docs/AUDIO-SYNC.md) | How the clap finder works |
| [EXPORT](docs/EXPORT.md) | Every number behind the presets |
| [COMMANDS](docs/COMMANDS.md) | The Phosphor / GGUF command bus |
| [BUILDING](docs/BUILDING.md) | Build, package, release |
| [TESTING](docs/TESTING.md) | What's tested, where, and the manual checklist |
| [LICENSING](docs/LICENSING.md) | GPL-3.0-or-later, trademarks, third parties |

## Licence

GPL-3.0-or-later. Copyright © 2026 Dennis Walter Godowsky. The names
"Phosphor" and "Phosphor Film" and the icon are trademarks: forks must
rename ([TRADEMARKS.md](TRADEMARKS.md)). Third-party notices:
[THIRD-PARTY.md](THIRD-PARTY.md).
