# Changelog

## 0.2.2 — 2026-12-27

Anamorphic made easier, and Film looks after your graphics card.

**New**
- **Scale for this lens**: one menu at the top of every video clip. Pick the lens and Film sets the squeeze, what the lens covers and the corner trim, and the film takes the new shape. Your own lenses come first, then Sirui's, then plain numbers.
- **Measure it from this clip**: put an oval around something round, press Snap to edges, and Film works out the lens's real squeeze. For odd lenses, and for ones that aren't quite what's printed on them. Save the result as one of My lenses.
- **Your graphics card**, in the Codecs and GPU window: Film finds the maker (or you pick it), says whether it's fully used, and if not, what to do on your system. Film never installs a driver or asks for your password.
- The card and the codecs are checked at every start. Something new opens that window, something you've already seen is a short message, and if all is well you see nothing.

**Fixed**
- A squeeze typed in by hand showed as "Off" in the menu.
- Picking a lens threw away the clip's "Crop to" setting.
- Squeezes can have three digits (1.575x).

## 0.2.1 — 2026-12-23

Phosphor Film can now be installed and updated from your software store.

**New**
- Every scene on the timeline shows the picture it starts with.
- A proper store page, with pictures.
- The version is in the title bar.

**Fixed**
- H.264 exports on NVIDIA cards failed with "not-negotiated": cards were handed a picture with transparency, which they label in a way GStreamer then refuses. Each graphics card encoder is now also tried for real before Film relies on it; if one doesn't work, the processor does the job.
- Opening several files at the same moment could end the program.
- AMD and Intel graphics: exports and recording use the card where the system has a video driver for it (it was passed over before), at the quality asked for. Rocky and RHEL 10 don't ship AMD's video driver, so there the processor does it.
- Blu-ray exports on NVIDIA cards stay under the disc's 40 Mbit/s limit at their peaks too.
- Titles and captions came out far too large, up to four times on a full HD film, and the preview didn't match the export. They now take the share of the picture they say, at every size. **If you made titles in 0.2.0 or earlier, check their size:** they will look smaller.
- The Codecs window gave Rocky's commands on Red Hat Enterprise Linux, where two of them don't work. It now gives Red Hat's.
- On a very small Rocky install Film could fail to start, because GTK needs a graphics library it doesn't ask for. The RPM now brings it.
- The record button could show an empty box on a stock Rocky.

**Building**
- `phosphor-release` can build Film: `make test`, `make appimage` and `build-aux/setup-build-deps.sh` build the editing library (GES) inside the checkout and install nothing for it.

## 0.2.0 — 2026-12-22
From bare bones to a full beginner editor. Rocky Linux 10 first, with the first RPM.

**New**
- Tools on the left: Text, Captions, Effects, Transitions, Sounds, Shape, Assistant.
- Trim both ends of any clip, drag scenes into a new order, move sounds and labels between lanes, snapping.
- Right-click a highlighted stretch: speed, dub, silence, export just that part.
- Speed 10–800% with sound at its normal pitch.
- Transitions, fades, crop, zoom, turn, mirror, opacity, movement, styles, VHS, grain, blur.
- Green screen in one button, with pictures, looping videos or a blurred copy behind.
- Two overlay tracks: picture-in-picture, logos, name labels.
- Captions written by a speech model on this computer (Phosphor's, or whisper.cpp); edit, style, `.srt` in and out.
- Assistant: a GGUF model proposes edits, you apply them.
- Shorts in one click; square, 4:5, 4:3 and scope shapes.
- Silver Screen Export: MP4, AVI, GIF, WAV, FLAC, MP3, M4A, Opus; 480p to 6K; frame rates; several sizes at once; time left; Stop.
- Sounds: your music and effects folders, ten built-in effects. Volume to 200%, sound fades, voice removal, separate a clip's sound.
- RAW stills (RW2 and others) at full size. Sirui lenses by name.
- Projects save themselves; a crash offers your film back; closing asks first. F10 full screen.
- RPM for Rocky/RHEL 10. The build needs no manual GES step any more.

**Fixed (all were in 0.1)**
- Crashes and freezes during quick edits (three separate causes, D37).
- Delete on a song also cut the film above it.
- Trimming music or a label moved the film.
- Phone clips recorded upright came in stretched.
- Titles with `&` or `<` showed nothing.
- An export could overwrite the clip it was made from; a failed one left a broken file.
- New and Open threw unsaved work away.
- Narration landed late by however long playback took to start.
- `sync_audio` ignored its `reference`.
- `--export` failed with a relative output path.
- Typing "s" or a space in a text box split the film or started playback.
- Title margins differed between preview and export.
- A black frame could flash at a cut, or a cut land one frame early or late.
- Skipping to a point just after two close cuts could show grey rubbish in players (x264 and x265 exports).
- On Rocky, cropped clips could end the program (libav and videocrop).

## 0.1.1 — 2026-12-20
Anamorphic made seamless, and capture-card recording.
- The film's shape follows the first clip after desqueeze (no more 16:9 crop until you press a button).
- Lens question when 4:3 / open-gate clips are added; project lens; "Use on N other clips recorded at W×H".
- Lens stored in files Film records and read back on import.
- Viewer: "As recorded" A/B toggle and frame lines (2.76 → 4:3).
- Export: "Keep recorded pixels" for anamorphic films (aspect flag, no resample).
- New: Record from capture card, with live desqueeze, sound, meter, optional baked desqueeze; `--list-capture-devices`.
- Command bus: `desqueeze_all`, `export` takes `keep_pixels`.
- **Fixed:** export bitrate/quality settings were never applied in 0.1.0 (encoders ran on defaults).
- Flatpak: device access for capture cards.

## 0.1.0 — 2026-12-19
First release.
- Timeline: Video, Audio 1–4, Narration; GPU preview and scrubbing; cut/copy/paste/delete with ripple; split; undo/redo; zoom.
- Add clip/image from the right-click menu or by drag-and-drop; gap opens when needed; pictures and titles stretch from their right edge.
- Clap sync for separate sound recordings, with confidence.
- Look: .cube/.lut, LUT strength, white balance, brightness, shadows, highlights; GPU (GstGL) with CPU fallback.
- Anamorphic desqueeze: Full frame / Super 35, any factor 1.01–3.00×, crop to delivery shapes, corner trim, My lenses.
- Title cards and rolling credits, any installed font, animations.
- Narration recording with live meter and waveform.
- Export: Blu-ray player ready (.m2ts), Blu-ray archive (fill the disc), Jellyfin HEVC / H.264. NVENC when available.
- Codecs window: detection, legal notices, distro install commands (never installed by Film).
- Phosphor command bus (local socket, off by default) and `--cmd`, `--export`, `--check-codecs`, `--selftest`.
- Packaging: AppImage, Flatpak manifest, source tarballs; `scripts/build-ges.sh` for Rocky/RHEL 10.
