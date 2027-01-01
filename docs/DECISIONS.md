# Decisions

Every choice that shaped Phosphor Film, with the reason. Numbered so later
versions can refer back. Newest last. A decision is never deleted: if it's
reversed, a new entry says so and why.

## 0.1.0 (2026-12-19)

**D1 — Rust + GTK 4 + libadwaita.** Chosen by Dennis over PySide6 (Phosphor,
Photo, Burn, Doc Doc) and over building on MLT. Matches Phosphor Mic; a video
editor's hot paths benefit from compiled code; GTK 4 has a GPU-backed
renderer and a GStreamer sink that hands frames straight to it.
Floors: GTK 4.14, libadwaita 1.5, GStreamer 1.24 (Ubuntu 24.04 build host;
Rocky 10.3 has GTK 4.16 / GStreamer 1.26.7).

**D2 — GStreamer Editing Services (GES) as the engine.** GES is the editing
layer under Pitivi: timeline, layers, trimming, mixing, titles, keyframes and
rendering, all on GStreamer, so hardware decoders (NVDEC) and encoders
(NVENC) plug in without code of ours. Alternative was a hand-written
FFmpeg engine: months of work to reach what GES already does.
Cost: EL10 doesn't package GES → `scripts/build-ges.sh` (D15).

**D3 — The project file is the truth.** Edits change a plain struct
(`project.rs`), saved as JSON (`.pfilm`), and the GES timeline is rebuilt
from it. Every edit is a small pure function (`edit.rs`) shared by the
mouse, the command bus and the tests. Rebuilds take milliseconds at
beginner project sizes. Grade sliders debounce the rebuild (180 ms).

**D4 — Ripple by default.** Cutting/deleting/inserting time acts on every
track so sound never drifts from picture — the commonest beginner mistake.
"Only this track" exists and leaves a gap.

**D5 — Add-where-dropped, gap only when needed.** Adding a clip to an empty
stretch of a track just places it. If something's in the way, a gap the
clip's length opens on all tracks and the clip fills it (Dennis's spec).
A drop inside a clip snaps to its nearer edge so nothing is split by accident.

**D6 — Pictures and titles stretch from their right edge** with a glowing
handle and a resize cursor; later material moves along on every track.

**D7 — Up to 4 extra audio tracks + a Narration track.** Camera sound stays
with its video clip; separate recorders go on Audio 1–4.

**D8 — Clap sync by onset cross-correlation** (docs/AUDIO-SYNC.md). Shows
confidence and asks before moving a clip when unsure.

**D9 — Grade order: LUT → white balance → brightness → shadows/highlights,**
on the display-referred (post-LUT) image. Simple and predictable for
beginners. Pre-LUT (log-space) exposure is on the roadmap.

**D10 — Bake the whole grade into one 3D table.** Every grade step depends
only on the pixel's colour, so the CPU evaluates the maths once on a 65³
lattice and the GPU (or CPU fallback) does one trilinear lookup per pixel.
One implementation of the maths, two ways to run it; tests check
GPU-vs-CPU agreement within 3/255.

**D11 — GPU grade is a GstGL filter (`phosphorgrade`).** GstGL binds the
input frame on texture unit 1 when drawing, so our table uses unit 2
(found by test; using unit 1 silently sampled the frame instead).

**D12 — `.cube` and `.lut`.** `.cube` 1D/3D with domains; `.lut` read as
cube syntax when present, else Autodesk/Discreet 1D integer tables.
`.vlt` and `.3dl` are roadmap.

**D13 — Codecs are never bundled** (docs/CODECS.md). Film detects, explains,
and shows install commands behind an opt-in notice; it never installs.

**D14 — AppImage uses the host's GTK, libadwaita and GStreamer,** bundling
only GES (used when the host has none). Bundling GStreamer would mean
bundling or omitting codecs; using the host's keeps codec choice and the
NVIDIA driver's own libraries with the user. Cost: the host needs GTK 4 and
GStreamer installed (every target desktop distro has them).

**D15 — `scripts/build-ges.sh` for EL10** builds the GES release matching
the host's GStreamer exactly, verified against the published SHA-256, into
/usr/local; Film adds /usr/local's plugin folder itself.

**D16 — Rocky 10 codecs come from EPEL + RPM Fusion:** EPEL's
`gstreamer1-plugin-libav` with RPM Fusion's `ffmpeg-libs`, installed with
`--allowerasing` because a desktop already has EPEL's `libavcodec-free`
(no H.264) and a plain install fails. RPM Fusion EL10 has no
`gstreamer1-libav`. Verified in a Rocky 10.3 container.

**D17 — Desqueeze by placement, not by a filter.** Each clip is placed on
the canvas with GES position/size properties; the compositor scales once.
S35/FF choice drives presets and the automatic Super 35 crop of full-frame
footage shot with an S35-only lens (docs/DESQUEEZE.md).

**D18 — Titles are clips on the Video track** (cards, not overlays) so
beginners move and cut them like anything else. Animations are keyframes:
alpha via an effect, motion via `deltay` bound directly on GES's
textoverlay (GES doesn't expose it as a child property).

**D19 — Export presets, not settings.** Three goals, four presets
(docs/EXPORT.md). Encoders configured as they appear in the render
pipeline, setting only properties that encoder has; chosen encoders are
ranked for the run because encodebin ignores unranked ones (avenc_aac).

**D20 — Command bus: JSON lines over a 0600 Unix socket, off by default.**
Every UI change goes through the same functions; `list_commands` gives a
model the catalogue. No network listener (Phosphor Link reaches it through
Phosphor, not directly).

**D21 — 8-bit processing pipeline in 0.1.** GES's compositor runs 8-bit
here; fine for H.264/HEVC delivery, can band on heavy V-Log pushes.
16-bit processing is roadmap item 0.2 #1.

**D22 — Nothing leaves the machine.** No telemetry, no update checks, no
accounts, no network code apart from the local socket (and, from 0.2, the
language engine on 127.0.0.1: D36).

## 0.1.1 (2026-12-20)

**D24 — The film follows its first clip after desqueeze** (`canvas_auto`
now means "follows"); the first clip only sets the frame rate on import.
0.1.0 set the shape from the squeezed recording, so a 1.33x clip was
cropped back into 16:9 until you pressed "Make the whole film this shape".

**D25 — Lens priority on import: file tag → project lens → ask.** Ask
only for 4:3 / 3:2 shapes (aspect ≤ 1.55), once per batch.

**D26 — Keep-recorded-pixels export uses a square-pixel timeline** with
non-uniform placement, and adds the aspect flag at the end (Matroska
display size; x264/x265 `sar=`). Putting the aspect in the timeline's caps
made the compositor resample on its own (tested: 14% too narrow), and
rewriting caps into the encoder broke negotiation.

**D27 — Fix: encoder settings are hooked before render settings.** GES
builds the encoder and muxer while applying the render settings, so 0.1.0's
hook never saw them: every export ran on encoder defaults (the 40 Mbit/s
Blu-ray cap included). Now hooked first, plus a sweep of existing elements.

**D28 — Capture records the original by default** and stores the lens in
the file; "bake" is optional. One resample instead of two.

**D29 — Live preview desqueeze is GTK's job** (an AspectFrame stretching
the GPU paintable), not a GStreamer scaler: free, and lens changes are instant.

**D30 — Captures are Matroska + FLAC**: survives interruption; lossless,
patent-free sound.

## 0.2.0 (2026-12-22)

**D31 — Every scene edit moves the film; nothing else does.** Trimming or
deleting on the Video track ripples every track. Sounds, labels and overlays
never push or cut the film: they take a free lane, else the next free spot.

**D32 — Transitions are overlaps.** Two scenes joined by a transition overlap
on the timeline and the film gets shorter by that much, never by more than
half of either scene. Each newcomer plays on a layer above the last.

**D33 — One yardstick for frame rate and size.** The film takes its shape and
frame rate from the first clip. Exports default to that rate and to 1080p
MP4. The feature list asked for both 24 and 30 as the default; matching the
footage never drops or repeats a frame, and both are one click away.

**D34 — Our own speed element.** GStreamer's `videorate` misplaces frames
when a clip starts partway into its file, so slow motion on a trimmed clip
showed the wrong footage. `phosphorspeed` only rescales time stamps.

**D35 — RAW stills use the picture inside the file.** The S5II, S5IIX and
S1II store a full-size JPEG in every RW2, with the camera's colour. No RAW
decoder to carry, and Phosphor Photo exists for developing RAWs.

**D36 — Models propose, people apply.** The assistant can only suggest
commands from a fixed list, with clips that exist, and each is tried on a
copy first. It can't open, save, export or read files. Speech and chat run
on this computer with engines Phosphor (or you) installed; Film downloads
nothing and talks only to its own engine on 127.0.0.1, behind a random key.

**D37 — A new pipeline for every edit.** 0.1 changed the running one. GES
isn't safe that way: decoder threads walk lists being changed, freed clips
play for a moment on restart, and asking it for a new file runs the whole
app's event loop inside the call. Now files are opened ahead of time, the
old pipeline is shut down, and a clip's look is built only when it plays
(`phosphorlook`). An edit to a 60-scene film went from 3 s to 0.3 s on two
cores. A one-line patch to gst-plugin-gtk4 (third_party/) removes the last
freeze.

**D38 — The RPM carries a private GES.** Enterprise Linux doesn't package it.
The spec builds the release matching the system's GStreamer into
`/usr/lib64/phosphor-film`, invisible to other programs and to RPM's
dependency tables. When Rocky updates GStreamer's minor version, rebuild.

**D39 — Exports are written beside the target and renamed when done**, never
over a clip the film uses, and a film with a missing clip won't export.

**D40 — Our own icons, built in.** Icon themes drop names and some systems
have no SVG loader.

**D41 — Scenes fit whole frames.** Two scenes a nanosecond apart draw a black
frame between them. So scene lengths are rounded down to whole frames
(`edit::whole_frames`), later items follow, and the engine puts every picture
on the output's frame grid with GStreamer's own rounding (`on_frame`).
Encodebin's videorate is off: it lost a frame at some cuts.

**D42 — Every key frame is a full one.** `min-keyint=1` for x264 and x265, a
key frame at least every 48 frames. Otherwise players jump to places that
can't be decoded on their own. Costs a little file size.

**D23 — Copyright held by Dennis Walter Godowsky personally; GPL-3.0-or-later;
names/icon as trademarks** (same as the rest of the suite).

**D43 — Text sizes are pixels worked out by Film.** GStreamer's textoverlay
multiplies the font by the film's width / 640 (`auto-resize`) and by the
screen's dpi for point sizes. Both are off: a size is a share of the picture
height, the same in the preview and in every export.

**D44 — The RPM in the Phosphor repository is the main way to get Film.** It
meets `STANDARDS.md` in phosphor-packages: it needs only BaseOS and AppStream,
and its store page has pictures. Codecs stay the user's own step, and the page
says so. GES is built from a file whose checksum is in `build-aux/ges.sh`.

**D45 — One picture per scene on the timeline.** Read in the background, one
at a time, at the scene's first half second. A full strip of pictures waits
for proxies (0.3): it would mean decoding 6K files all over.

**D46 — Graphics card encoders are tried before they're trusted.** One that is
listed can still refuse to work (driver, label, session limit). `gpu_encoders`
encodes a second with each, once per run, one picture at a time and with the
strict settings GES uses, and leaves out what fails, so an export falls back to
the processor.
`--selftest` shows the result.

**D47 — Graphics card encoders get NV12 (P010 for 10-bit), never a choice.**
Given one, NVENC takes the timeline's VUYA, labels its output BT.709, and GES
then demands that label on the input too: "not-negotiated" (`fed_caps`,
reproduced in tests/card.rs). H.264 from cards may be any variant of "high"
(`asked_caps`).

**D48 — Order: NVIDIA, then AMD/Intel (VA-API), then the processor.** Rocky and
RHEL 10 have no AMD VA-API driver (checked 2026-12-24: not in their Mesa, nor
in EPEL or RPM Fusion for EL10), so AMD exports there use the processor.
Fedora (RPM Fusion), Debian and Arch have it.

**D49 — Files are opened one at a time.** GES waits for a file in the program's
main loop and credits it to whichever thread notices, so two threads opening
files can end the program. `Engine::open` holds a lock.

**D50 — Film advises on graphics drivers and never installs them.** An editor
that asks for the administrator password, adds repositories or changes a kernel
driver behaves like malware and can stop a computer from starting. So: the
card is found from /sys, advice comes from a fixed list (`gpu.rs`), commands
use only the distribution's package manager and RPM Fusion, and without `-y`,
so the person sees what changes. NVIDIA's driver is never a command, always the
official guide. A button that hands packages to GNOME Software was left out:
on Rocky the codecs need `--allowerasing`, which it can't do.

**D51 — One lens menu, always in sight** (`desqueeze::choices`), the same list
on the clip, on import and for the capture card. Picking a line sets
everything the lens decides and nothing the clip or film decides.

**D52 — Measuring beats a list of lenses.** Printed factors are rounded: an
owner who measured a Sirui 35mm "1.6x" got 1.575x, and Sirui says the Venus
squeeze shifts a little up close. So the list keeps the makers' numbers, and
`measure.rs` finds the real one from a round thing in the picture. By hand
alone it was 2% out (1.54x for 1.575x: one screen pixel per side), hence Snap
to edges, which looks for the strongest edge around the oval at up to 2400
pixels wide. One factor per clip: drift within a shot isn't corrected.

**D53 — The computer is checked at every start,** because a system update can
break a driver any day. The last result is kept: only a change opens a
window, so nobody is nagged daily about a card they've decided to leave.

**D54 — Camera looks are built in, and are nobody's look.** A newcomer with
V-Log footage sees a grey picture and is told to go and find a LUT file. So
`camera.rs` converts V-Log, HLG and S-Log3 itself: the makers' published
curves, colour matrices worked out from the published primaries (the V-Gamut
one is tested against Panasonic's own), then Film's own gentle roll-off into
white. It runs before the LUT and everything else. It is deliberately not a
copy of any maker's LUT, which are theirs; those still load. It is 8-bit like
the rest of the pipeline until 16-bit processing lands, so a strong grade on
log footage can band.

**D55 — Smooth copies are made without asking, and never reach an export.**
Asking a newcomer "transcode to proxies?" is a tutorial topic. Film makes a
full-HD copy (JPEG pictures, uncompressed sound, Matroska; encoders every
distribution has) of any file bigger than full HD or in 10-bit 4:2:2, one at a
time in the background, under the cache folder. Only the viewer's engine is
handed copies (`Engine::copies`); `render` never is, and a test compares both
paths. The copy's name comes from the file's path, size and date, so a changed
file never shows a stale copy. Copies say JPEG's own colour coding out loud:
without that, every colour came back slightly wrong (found by the test).
Files filmed sideways are left alone for now.

**D56 — Desqueeze a folder is the timeline, one clip at a time.** Each file
becomes a one-clip film and goes through the normal export (`batch.rs`), so
the result is what the timeline would have shown. Results go to a
"Desqueezed" folder with a new name; nothing is overwritten, ever.

**D57 — Scopes speak.** A waveform means nothing to a newcomer, so under the
graphs is one sentence about the only three things they need to hear: burnt
whites, crushed blacks, unconverted log footage. Off until asked for.
