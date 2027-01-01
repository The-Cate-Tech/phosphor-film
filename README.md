<p align="center"><img src="data/icons/hicolor/256x256/apps/io.github.the_cate_tech.PhosphorFilm.png" width="128" alt="Phosphor Film icon"></p>

# Phosphor Film

A beginner-first video editor for Linux, from the Phosphor suite (Cate-Tech).
Bare bones on purpose: easy steps, real camera files, GPU preview, and
nothing ever leaves your machine. First target camera: **Lumix S5II / S5IIX**.

> Status: **0.3.0.** Built and tested on Rocky Linux 10.3, the reference
> system; what that covers is in [docs/TESTING.md](docs/TESTING.md). Its
> self-test passes on a real RTX 4070 Ti Super; editing real camera footage
> there is the next step.

![Phosphor Film](docs/screenshots/main.png)

## What it does

| | |
|---|---|
| **Edit** | Drag files onto the timeline. Trim either end of a clip, drag scenes into a new order, or drag across the timeline to pick a stretch and cut, copy, delete, slow down, dub or export just that. Undo/redo. Your project saves itself, and comes back after a crash. |
| **Speed** | 10% to 800%, for a clip or a highlighted stretch. Sound keeps its pitch. |
| **Text** | Opening titles, name labels, words on screen, rolling credits. Click one or drag it on. Any installed font, colours, animations. |
| **Captions** | A speech model on your computer writes them; you correct them. Draw them on the picture, save a `.srt`, or both. [docs/LOCAL-AI.md](docs/LOCAL-AI.md) |
| **Effects** | Black and white, sepia, vintage, cinema, VHS, grain, blur, dark corners, flash, slow zooms, pulse, shake. |
| **Transitions** | Crossfade, dip to black, slides, push, zoom. |
| **Green screen** | One button finds the green or blue. Put a picture, a looping video or a blurred copy behind. |
| **Overlays** | Picture-in-picture, logos and labels on two tracks over the film. |
| **Shape** | One button turns the film into a vertical Short. Also square, 4:5, 4:3, scope. |
| **Sound** | Camera sound plus 4 tracks. **Clap sync** for separate recorders. Music and effects folders, ten built-in effects, volume to 200%, fades, dubbing over a stretch, narration with a live meter. |
| **Look** | **Filmed in** V-Log, HLG or S-Log3: pick it and the flat picture becomes normal colours, no LUT file needed. .cube/.lut files too, white balance, brightness, shadows, highlights, contrast, colour strength. Scopes that say in plain words what is wrong. On the GPU, CPU fallback. |
| **Heavy files** | 6K and 10-bit 4:2:2 camera files get a small copy to edit with, made in the background. Exports always read your originals. |
| **Anamorphic** | Desqueeze for full frame and Super 35, any factor 1.01–3.00×, Sirui lenses by name, live desqueeze from a capture card, a whole folder of clips desqueezed in one go, exports that keep the recorded pixels. [docs/DESQUEEZE.md](docs/DESQUEEZE.md) |
| **Photos** | JPEG, PNG, TIFF, WebP, and RAW (RW2, ARW, CR2, CR3, RAF, NEF…) through the full-size picture the camera stores inside. |
| **Silver Screen Export** | MP4 for YouTube and X, Jellyfin, Blu-ray, AVI, GIF, or sound only. 480p to 6K, several sizes in one go. [docs/EXPORT.md](docs/EXPORT.md) |
| **Assistant** | Load a GGUF model and say what you want changed. It proposes, you press Apply. [docs/LOCAL-AI.md](docs/LOCAL-AI.md) |
| **Phosphor link** | Off by default. Lets Phosphor send simple JSON commands. [docs/COMMANDS.md](docs/COMMANDS.md) |

## Install

**Rocky Linux / RHEL 10 (recommended):** add the Phosphor
software repository once, then install Film:

```
sudo dnf install https://the-cate-tech.github.io/phosphor-packages/phosphor-repo.rpm
sudo dnf install phosphor-film
```

After the first command you can also find it in GNOME Software: search for
"phosphor". It then updates with the rest of your system. It brings
everything Film needs except codecs.

**AppImage** (Releases): download, `chmod +x`, run. Uses your system's GTK 4,
libadwaita and GStreamer. Tested on Rocky 10 for this version; Debian and
Arch passes are on the [roadmap](docs/ROADMAP.md).

**Flatpak:** not offered for this version (docs/ROADMAP.md).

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
phosphor-film --export film.pfilm mp4 film.mp4 1080p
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
| [LOCAL-AI](docs/LOCAL-AI.md) | Captions and the assistant: engines, models, limits |
| [COMMANDS](docs/COMMANDS.md) | The Phosphor / GGUF command bus |
| [BUILDING](docs/BUILDING.md) | Build, package, release |
| [TESTING](docs/TESTING.md) | What's tested, where, and the manual checklist |
| [LICENSING](docs/LICENSING.md) | GPL-3.0-or-later, trademarks, third parties |

## AI assistance

Written with AI assistance (Claude, by Anthropic). Dennis Godowsky decides what it does and answers for it. Details: [AI-POLICY.md](AI-POLICY.md).

## Licence

GPL-3.0-or-later. Copyright © 2026 Dennis Walter Godowsky. The names
"Phosphor" and "Phosphor Film" and the icon are trademarks: forks must
rename ([TRADEMARKS.md](TRADEMARKS.md)). Third-party notices:
[THIRD-PARTY.md](THIRD-PARTY.md).
