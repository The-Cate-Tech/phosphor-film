# Testing

## Automated (2026-12-19)

| Suite | What | Count |
|---|---|---|
| Unit (`cargo test --lib`) | LUT parsing/lookup, grade maths and bake, desqueeze geometry, clap sync (synthetic), edits (ripple, paste, stretch, gap), export maths, commands + socket (0600), codec/distro detection, titles, GPU-vs-CPU grade | 61 |
| End to end (`tests/engine.rs`) | Builds camera-like MOVs (H.264 + 24-bit LPCM with a clap) and a WAV: probe → clap sync within 10 ms → edits → LUT grade → picture → title + credits → save/load → export → probe output. Anamorphic 1.33× export shape. Animated titles render. | 3 |

### Distro runs, 2026-12-19 (`scripts/test-distros.sh`)
Release binary in clean containers using each distro's own GTK, GStreamer
and GES; codecs installed exactly as docs/CODECS.md tells users to.

| Distro | GStreamer | GES | Unit | End to end (real H.264) | GUI starts |
|---|---|---|---|---|---|
| Rocky Linux 10.3 | 1.26.7 | built by `scripts/build-ges.sh` | 61/61 | 3/3 | yes (Weston, Wayland) |
| Fedora 43 | 1.26.11 | distro | 61/61 | 3/3 | yes (Xvfb) |
| Arch | 1.28.10 | distro | 61/61 | 3/3 | yes (Xvfb) |
| Debian 13 | 1.26.2 | distro | 61/61 | 3/3 | yes (Xvfb) |

AppImage on stock Rocky 10.3 (no codecs, no GES): starts, uses its bundled
GES against GStreamer 1.26.7, window opens under Wayland.
GPU grade vs CPU grade agreement (within 3/255) tested on Mesa (llvmpipe).

Found and fixed by these runs: Debian's `gtkwaylandsink` crashing when
auto-picked without a display (now de-ranked); Rocky needing
`--allowerasing` for `ffmpeg-libs` (D16); Fedora containers ship a
non-working `noopenh264` stub (use RPM Fusion).

### Not covered by automation yet
Real NVIDIA GPU (NVDEC/NVENC, GL grade on hardware), real S5II files,
microphone recording, Wayland/X11 desktop interaction. That's the manual list.

## Manual checklist (Petra, before tagging)
1. `phosphor-film --selftest`: GPU grade "works", nvh264dec/nvh265dec/nvh264enc/nvh265enc "yes".
2. Drag in an S5II HEVC 10-bit clip: info says "Decoded on the GPU". Scrub the ruler: smooth.
3. Drag in an H.264 4:2:2 ALL-I clip: info explains CPU decode. Try preview 540p.
4. Drag across 2 s, Delete: gap closes on every track. Undo. Cut, move playhead, Paste.
5. Right-click empty Video lane → Add clip/image → a PNG: gap opens and fills. Drag its green edge: length label follows; release; later clips move.
6. Put a Zoom WAV on Audio 1 → Sync to camera sound: clap lines up (zoom in to check).
7. Load a V-Log clip, apply Panasonic's V-Log→V-709 .cube; move temperature and shadows: preview updates live.
8. Anamorphic: 1.33×, Super 35 lens on full-frame footage: warning shows, corners cropped, result size shown; Make the whole film this shape.
9. Add title card, change font (pick an odd one), animation Rise: plays rising. Add credits: they roll off the top.
10. Headphones on, Record narration over 10 s: meter moves, waveform draws, take lands on Narration.
11. Export Jellyfin HEVC (GPU), Blu-ray player BD-50, Blu-ray archive BD-25: files play in mpv/Jellyfin; sizes match the estimate.
12. Preferences → Let Phosphor control Film; `phosphor-film --cmd '{"cmd":"status"}'` answers; switch off: socket gone.
