# Roadmap

Film grows in small, finished steps. Each version keeps the beginner path
untouched. The end goal: a complete editor that Phosphor or a local model can
drive by voice, without anyone needing a tutorial.

Rocky Linux / RHEL 10 and newer is the reference system: every version is
built and tested there first. Other distributions follow.

## Done
- **0.1** Timeline, clap sync, LUTs, desqueeze, titles, narration, Blu-ray and Jellyfin export.
- **0.1.1** Seamless anamorphic, capture card with live desqueeze.
- **0.3.0** Camera looks without a LUT file, smooth copies of heavy files, desqueeze a folder, welcome panel, scopes.
- **0.2.2** One lens menu, measuring a lens from a clip, card and codecs checked at every start.
- **0.2.1** In the software store, pictures on the timeline, true text sizes.
- **0.2** The beginner toolbox: speed, transitions, effects, green screen, overlays, captions, assistant, shapes, exports, RPM.

## 0.2.x: real machines, other distributions
1. **Petra pass** (RTX 4070 Ti Super): the manual list in [TESTING](TESTING.md), with real S5II/S5IIX footage, NVDEC, NVENC and a microphone.
2. **Debian 13 test pass**: AppImage, then a `.deb` in the style of the RPM. Debian has its own GES package.
3. **Arch test pass**: AppImage against rolling GStreamer, then a PKGBUILD.
4. **Fedora test pass**: the same RPM spec against Fedora's own GES.
5. Flatpak rebuilt for 0.2.

"Test pass" means `scripts/test-distros.sh`, the manual list, and one
finished film exported on that system.

## 0.3.x: trust the picture, the rest
Done in 0.3.0: camera looks, smooth copies, scopes (histogram and waveform).
1. **16-bit processing** end to end, so heavy V-Log grades don't band. Film still works in 8-bit, and the camera looks are applied in 8-bit too.
2. Use the camera's own proxy files where the card has them, in place of making copies.
3. **Split 4-channel XLR sound** onto separate tracks.
4. Curves, colour wheels, a vectorscope, log-space exposure.
5. Close-focus squeeze correction for lenses whose factor drifts (e.g. Venus).
6. More camera looks (Canon Log, F-Log, N-Log, D-Log), each checked against the maker's own paper.
7. Desqueeze a folder: sub-folders, and a visually lossless editing format.

## 0.4: your channel
1. **Brand kit**: logo, colours, fonts, opening and closing screens, used from one place.
2. **Project templates**, yours and a few of ours.
3. More animation: per-letter titles, spin, keyframes you can see and drag.
4. Background blur and replacement **without** a green screen (needs a local segmentation model).
5. **AI voice isolation** for dubbing. 0.2 removes what's equal in both speakers, which only works on some recordings.
6. Ducking under narration, loudness matching, Phosphor Mic's clean-up for sound already recorded.

## 0.5: Phosphor in the loop
1. Talk instead of type, through Phosphor.
2. Edit by transcript: delete the words, the video goes too.
3. Phosphor React recordings open as a ready-made project.
4. Phone and USB cameras as live sources.
5. Hand finished films to the NAS or Jellyfin library.

## Later
Playable Blu-ray menus with Phosphor Burn, chapters, HDR, AV1, multi-cam,
BRAW and ProRes RAW as opt-in plugins (vendor SDKs the user downloads),
Flathub.

## Will not do
Telemetry, accounts, cloud storage, bundled patented codecs.
