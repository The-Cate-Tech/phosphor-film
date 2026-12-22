# Silver Screen Export

| Preset | Video | Audio | File | Use |
|---|---|---|---|---|
| YouTube, X and most things | H.264 4:2:0, constant quality 19 | AAC 256k | `.mp4`, index first | The default: 1080p, the footage's own frame rate |
| AVI | H.264 | MP3 256k, else PCM | `.avi` | Older software |
| Short GIF | ≤ 480 px, 12.5 fps, ≤ 20 s | none | `.gif` | Loops |
| Sound only | none | WAV 24-bit, FLAC, MP3 320k, M4A 256k, Opus 192k | | |
| Blu-ray player ready | 1920×1080 H.264 High@4.1, VBR, ≤ 40 Mbit/s | AC-3 640 kbit/s | `.m2ts` | Plays on Blu-ray players once authored |
| Blu-ray archive | full res (≤ 8192 wide) HEVC 10-bit, sized to fill the disc, ≤ 150 Mbit/s | AAC 256k (or Opus 192k) | `.mkv` | Best quality on a data disc (M-DISC) |
| Jellyfin (HEVC) | full res HEVC 10-bit, constant quality 22 | AAC 256k / Opus | `.mkv` | Small, high quality, modern TVs |
| Jellyfin (H.264) | ≤ 4096 wide H.264, constant quality 20 | AAC 256k / Opus | `.mkv` | Older TVs and browsers |

## Sizes
480p, 720p, 1080p, 1440p, 4K (3840×2160) and 6K (6144×3456), in the film's
own shape, counted the way YouTube does: scope at 1080p is 1920×804, a Short
is 1080×1920. H.264 stops at 4096 wide, so pick HEVC for 6K. "Also make it
in" writes extra sizes in the same go (`film 720p.mp4`).

## Safety
Files are written as `.name.part` and renamed when finished. Stopping or
failing leaves nothing behind. Film won't write over a clip the film uses.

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
`phosphor-film --export film.pfilm PRESET OUTPUT [SIZE] [FPS]`

`phosphor-film --export film.pfilm mp4 film.mp4 1080p 23.976`

Presets: `mp4`, `avi`, `gif`, `wav`, `flac`, `mp3`, `m4a`, `opus`,
`jellyfin-hevc`, `jellyfin-h264`, `bluray-player[-25|-50|-100]`,
`bluray-archive[-25|-50|-100]`. Sizes: `480p` to `6k`, or `film`.

## Not yet
Authoring a playable Blu-ray (BDMV, menus) is on the roadmap, with Phosphor Burn.
