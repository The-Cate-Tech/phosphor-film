# Export

| Preset | Video | Audio | File | Use |
|---|---|---|---|---|
| Blu-ray player ready | 1920×1080 H.264 High@4.1, VBR, ≤ 40 Mbit/s | AC-3 640 kbit/s | `.m2ts` | Plays on Blu-ray players once authored |
| Blu-ray archive | full res (≤ 8192 wide) HEVC 10-bit, sized to fill the disc, ≤ 150 Mbit/s | AAC 256k (or Opus 192k) | `.mkv` | Best quality on a data disc (M-DISC) |
| Jellyfin (HEVC) | full res HEVC 10-bit, constant quality 22 | AAC 256k / Opus | `.mkv` | Small, high quality, modern TVs |
| Jellyfin (H.264) | ≤ 4096 wide H.264, constant quality 20 | AAC 256k / Opus | `.mkv` | Older TVs and browsers |

## Fitting a disc
Usable bytes = nominal capacity × 0.96 (file system, spares, margin):
BD-25 24.0 GB, BD-50 48.0 GB, BD-XL 96.0 GB.
Video kbit/s = (bytes × 8 / seconds / 1000) × 0.985 (container) − audio.
Example: 2 h on BD-25 → ~25.6 Mbit/s video.
Blu-ray player ready caps at 40 Mbit/s (the format's video limit) and
refuses if the result would fall under 8 Mbit/s ("pick a bigger disc").

## Encoders, in order of preference
H.264: `nvh264enc`, `nvcudah264enc`, `x264enc`, `vah264enc`, (`openh264enc` Jellyfin only).
HEVC: `nvh265enc`, `nvcudah265enc`, `x265enc`, `vah265enc`.
Settings are applied as each encoder appears, only where it has that
property: NVENC VBR + `preset=hq`, 48-frame GOP; x264 with
`bluray-compat=1` and `vbv-maxrate=40000` for the Blu-ray preset.

## Keep recorded pixels (anamorphic, 0.1.1)
When every video clip shares one sideways squeeze, the Export window offers
**Keep recorded pixels**: frames are stored at their squeezed width with a
pixel-aspect flag, instead of being stretched. Example: 3840×2160 at 1.33x
is stored as 3840×2160 with sample aspect 133:100; players show 5106×2160.
- No resample: sharper, and smaller files.
- The encoder width limit applies to the stored width (no downscale of a
  5106-wide film to 4096 for H.264).
- Flag written twice: in the Matroska display size and, for x264/x265, in
  the bitstream (VUI sample aspect ratio). Jellyfin, mpv, VLC and ffmpeg
  honour it. NVENC files carry the container flag.
- Not for *Blu-ray player ready* (the disc format requires 1920×1080 square pixels).

Tested: a 1.33x clip exported this way keeps its exact pixels (colour-bar
widths match the source) and reports 851:640 sample aspect.

## Letterboxing
The Blu-ray player preset is always 1920×1080 (the format requires it).
A 2.39:1 film is fitted inside with black bars.

## From the terminal
`phosphor-film --export film.pfilm bluray-player-50 film.m2ts`
Presets: `bluray-player[-25|-50|-100]`, `bluray-archive[-25|-50|-100]`, `jellyfin-hevc`, `jellyfin-h264`.

## Not yet
Authoring a playable Blu-ray (BDMV, menus) is roadmap 0.6, with Phosphor Burn.
