# Roadmap

Phosphor Film grows in small, finished steps. Each version keeps the
beginner path untouched; new power goes behind "More" panels, never in the
way. The end goal: a complete editor that Phosphor (or a local GGUF model)
can drive by voice, without the user ever needing a tutorial.

## 0.1 — bare bones (this release)
Timeline with GPU scrubbing · cut/copy/paste/delete with ripple · 4 audio
tracks + narration · clap sync · LUT (.cube/.lut) + WB/brightness/shadows/
highlights · anamorphic desqueeze (FF/S35, any factor, My lenses) · pictures
with stretch · titles and credits with animations · narration recording ·
Blu-ray and Jellyfin export · Phosphor command socket.

## 0.1.1 — anamorphic, seamless (this release)
Film follows the first clip's desqueezed shape · project lens · lens question
on import · use on all clips like this · lens tag in files · As recorded
A/B · frame lines · keep-recorded-pixels export · capture card recording with
live desqueeze · fix: export encoder settings now applied.

## 0.2 — trust the picture
1. **16-bit processing** end to end (V-Log grades without banding), 10-bit HEVC export from a 10-bit pipeline.
2. **Proxies**: use the S5II's own proxy files automatically; make proxies for 6K ALL-I 4:2:2 (which no NVIDIA card before RTX 50 decodes in hardware).
3. **Split 4-channel XLR audio** onto separate tracks.
4. Trim handles on every clip (drag either edge), slip, and moving clips by dragging.
5. Read the S5II's own anamorphic metadata, if it writes any (being checked with exiftool on real clips).
6. Capture: multiple cards at once, timecode, and a "record and edit" mode that grows the clip on the timeline while recording.
7. Pre-LUT exposure and white balance (log-space) as an "Advanced" switch.
6. Real-machine test pass on Petra (RTX 4070 Ti Super), Layla's box (2× RTX 4060) and the travel laptop.

## 0.3 — colour, step two
Curves, lift/gamma/gain wheels, saturation, scopes (waveform, vectorscope),
`.vlt`/`.3dl` LUTs, more log profiles (after V-Log is proven, as with
Phosphor Photo), copy/paste grades, before/after split.

## 0.4 — Phosphor in the loop
1. **Natural language → commands**: Phosphor (or a bundled GGUF plug-in via llama.cpp) turns "cut the bit where I cough" into command-bus JSON, constrained by a grammar generated from `list_commands`.
2. Title animation by description: "make the letters drop in one at a time" → per-character keyframes.
3. Transcript-aware editing: Whisper (already in Phosphor) gives words with times; delete words to delete video.
4. Phosphor Link: control playback and export from the phone over Tailscale (through Phosphor, never a direct network listener).

## 0.5 — finishing
Transitions (dissolve, dip to black), audio fades and ducking under
narration, loudness normalisation (EBU R128), Phosphor Mic's voice cleanup
on the narration track, subtitles (SRT import/export, burn-in).

## 0.6 — delivery
Playable Blu-ray authoring (BDMV with menus) handed to **Phosphor Burn**,
chapter markers, YouTube/Vimeo-ready preset, HDR (HLG/PQ) export, AV1.

## Later
Multi-cam sync and switching, BRAW and ProRes RAW as opt-in plugins (vendor
SDKs the user downloads, with licence notices; never bundled), Windows
build, Flathub submission once the whole suite is ready.

## Will not do
Telemetry, accounts, cloud storage, bundled patented codecs.
