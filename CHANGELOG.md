# Changelog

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
