# Testing

Two parts: what was really run for 0.2.0, and what still needs a person at
the machine. Nothing here is a guess; untested things are listed as untested.

# 0.3.0 record (2027-01-01)
Written by Claude in a cloud session; nothing here was run by Dennis or on Petra.
- Every automated test on Rocky 10 (container, GStreamer 1.26.7), including
  the new ones: camera curves against the makers' published grey and black
  points and Panasonic's V-Gamut matrix; a 2560x1440 file's smooth copy has the
  same length, sound and shape, and a desqueezed, cropped film shown through
  the copy matches the one from the original; two clips desqueezed from a
  folder come out 850x360 and nothing is left behind when stopped.
- By mouse on Ubuntu 24.04 under X (no graphics card): the welcome panel; a
  3840x2560 file added, its copy made and shown; Scopes on.
- Not tested: real V-Log, HLG or S-Log3 footage (the looks are checked by
  numbers only, nobody has looked at a real clip through them); real S5II 6K
  ALL-I files through a smooth copy; how long copies take on real files;
  GNOME Software and KDE Discover for this version; KDE at all for Film;
  "Show the folder" on KDE; an AMD card; RHEL itself.

# 0.2.2 record (2026-12-27)
- Every automated test on Rocky 10. The measuring tests use a drawn ball with
  noise and soft edges: Snap to edges finds 1.33, 1.575, 1.6, 1.8 and 2.0
  within 0.01.
- By mouse, on a video of a ball squeezed 1.575x: a rough oval read 1.445x,
  Snap to edges made it 1.575x, and the ball came out round.
- The start check on a system with its codecs taken away: window at the first
  start, short message at the second, silence once they're back.
- Not tested: real footage from any lens, a computer whose card is missing its
  driver, clips filmed upright.

# 0.2.1 record (2026-12-23)
- `phosphor-release` was run start to finish on Rocky 10, with only GitHub's
  release step faked: every test, tarballs, AppImage, RPM.
- The store audit in phosphor-packages passes.
- On a bare Rocky 10: upgrade from 0.2.0, `rpm -V`, install through PackageKit
  (what GNOME Software uses), and Film's page and search result in the real
  GNOME Software window, from a test copy of the repository.
- New test: text takes the same share of a small and a large film. A 1080p
  film with a title and captions was exported and looked at.
- Dennis ran `--selftest` on Petra (RTX 4070 Ti Super) with 0.2.0: GPU grade,
  NVDEC and NVENC are all found.
- 2026-12-24, Petra (RTX 4070 Ti Super): the release build stopped twice at the
  four export tests, the first ever run with NVENC. The first fix (f105a25) was
  for the wrong cause. The real one (D47) is reproduced without a card in
  tests/card.rs, same error at the same element. Confirmed on the card with
  eaf961d: all engine and export tests pass with NVENC. That run then stopped on
  a crash in GES when two threads open files at once (tests/threads.rs).
- AMD: written from GStreamer's source and never run on an AMD card. To try on
  the NAS (Ryzen 8700G): `--selftest`, preview, an export.
- Not tested: RHEL itself, including the RHEL codec commands, which follow
  Red Hat's and EPEL's instructions; and everything in the list below.

# 0.2 record (2026-12-22)

## Where
| System | What was run |
|---|---|
| Rocky Linux 10 container (GStreamer 1.26.7, gst-libav 1.24) | Offline RPM build with every test; install on a bare system without EPEL; Film's own codec instructions followed word for word; an export; the window under Wayland (Weston, no GPU) |
| Ubuntu 24.04 (GStreamer 1.24.2) | Every test; the window driven with a real mouse and keyboard; stress runs |

RHEL 10 itself was not run: Rocky is built to match it. Fedora, Debian, Arch
and the Flatpak were last run for 0.1.1, not for 0.2 (docs/ROADMAP.md).

## Automated: `cargo test`
| Suite | Checks | Tests |
|---|---|---|
| library | edits (3,600 random ones too), captions, looks, lenses, export plans, project files | 121 |
| `look` | exports a film and looks at its pictures and sound: cuts, transitions, speed, green screen, titles, captions, crop, shapes, dubbing, exact frames, another frame rate | 14 |
| `exports` | MP4, AVI, GIF, sound only; sizes; stopping; never overwriting a source | 5 |
| `card` | exports through a stand-in for a graphics card encoder, and the trial that decides whether to use one | 3 |
| `threads` | files opened from six threads at once | 1 |
| `engine`, `capture` | clap sync, desqueeze, keep recorded pixels, recording | 7 |
| `ears`, `brain`, `raw` | captions, assistant and RAW stills. Skip themselves unless given a model or files | 3 |

The last three were run with real ones on Ubuntu: faster-whisper and
whisper.cpp, Qwen 2.5 0.5B, and RW2 files from an S5II, S5IIX and S1II plus
Sony, Canon and Fuji RAW. An old Olympus ORF and a Nokia DNG hold no picture
Film can use, and it says so.

## By hand, in the window
Trim, drag, split, range speed, typing titles, green screen, Shorts, captions,
assistant (apply, undo), sounds, export, several sizes at once, Stop, `.srt`
file, save question, recovery after a kill, F10.

## Stress
Random edits sent while playing, 200 to 350 at a time, with several different
seeds. Found three separate crashes and freezes; after the fixes, none.
The 95-scene film one run left behind was then exported: 2,564 pictures, all
evenly spaced, and no black frame outside a black title card.

## Not tested yet: please try these on real hardware
- [ ] NVIDIA: preview smoothness, NVDEC on 4:2:2 10-bit, NVENC exports, the GPU grade
- [ ] Real S5II / S5IIX files: 6K open gate, 5.9K, ALL-I, ProRes from an SSD, a long clip
- [ ] A real V-Log clip with your LUT and a Sirui desqueeze next to a known-good result
- [ ] A microphone: narration and dubbing, and that it lands in time
- [ ] The EZCAP card with live desqueeze
- [ ] An export of 30 minutes or more
- [ ] A Blu-ray export burned and played in a player
- [ ] GNOME and KDE on Rocky: file dialogs, dragging files in, fractional scaling
- [ ] A larger GGUF with the assistant; captions on real, noisy speech

If something breaks: menu, Codecs (or `phosphor-film --check-codecs`), and run
it from a terminal to see what it says.

# 0.1 record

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
1. `phosphor-film --selftest`: GPU grade "works", nvh264dec/nvh265dec "yes", nvh264enc/nvh265enc "works".
2. Drag in an S5II HEVC 10-bit clip: info says "Decoded on the graphics card". Scrub the ruler: smooth.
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

## 0.1.1 additions

Automated: 71 unit, 4 end-to-end (adds keep-recorded-pixels: exported
pixels match the source's colour-bar widths, sample aspect 851:640), 3
capture tests (GStreamer test sources standing in for a raw card and an
MJPEG card, with sound: original kept and lens tag read back on import;
baked desqueeze 640×360 → 960×360 at 1.5x with no tag; preview-only writes
nothing).

Manual on Petra:
13. Drop in a 4:3 or open-gate anamorphic clip: the lens question appears; pick it with "every new clip": the film reshapes (note shows the size); later clips arrive desqueezed.
14. "As recorded" toggles squeezed/desqueezed; frame lines 2.39 dim the right areas.
15. Export Jellyfin HEVC with "Keep recorded pixels": Jellyfin/mpv show the right shape; `ffprobe` shows the sample aspect.
16. `phosphor-film --list-capture-devices` lists the capture card with its modes and its HDMI sound.
17. Record from capture card: live preview is desqueezed; record 30 s; stop; the take lands on the timeline already desqueezed; play it.
18. Same with "Bake the desqueeze into the file": the file plays stretched in mpv.
19. Export Blu-ray player BD-50 of a long film: `ffprobe` bitrate is at or under 40 Mbit/s (0.1.0 ignored this).
