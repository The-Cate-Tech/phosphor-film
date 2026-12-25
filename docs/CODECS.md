# Codecs, the S5II/S5IIX, and the legal side

## What the cameras record

Panasonic's specifications for the S5IIX list:

| Container | Video | Audio |
|---|---|---|
| MOV | H.264 (4:2:0 8-bit, 4:2:2 10-bit ALL-Intra and LongGOP), H.265/HEVC (4:2:0 10-bit), Apple ProRes 422 HQ / 422 (S5IIX, to USB-SSD) | LPCM, 2 ch or 4 ch (with the XLR adapter) |
| MP4 | H.264, H.265 | AAC |

The S5II records the same minus ProRes. Both can output RAW over HDMI
(ProRes RAW to Atomos, Blackmagic RAW to a Video Assist on the S5IIX): those
are files made by the recorder, not the camera, and are on the roadmap as
opt-in plugins (BRAW needs Blackmagic's closed SDK; ProRes RAW has no Linux
decoder).

## What decodes where

| Format | Decoder Film uses | GPU? |
|---|---|---|
| H.264 4:2:0 8-bit | `nvh264dec` (NVDEC) if present, else `avdec_h264` | yes |
| H.264 4:2:2 10-bit (ALL-I, LongGOP) | `avdec_h264` (FFmpeg) | **no**: NVDEC on RTX 40 and older can't decode 4:2:2. RTX 50 can. |
| HEVC 4:2:0 10-bit | `nvh265dec` if present, else `avdec_h265` | yes |
| ProRes 422 / HQ | `avdec_prores` (FFmpeg) | no (NVDEC has no ProRes) |
| LPCM | built in | — |
| AAC | `avdec_aac` / `fdkaacdec` / `faad` | — |

Film raises NVIDIA decoders above software ones; GStreamer only uses them
for streams they accept, so 4:2:2 falls back to the CPU on its own. The
info under a clip says which path it took.

## Why Film includes no codecs

H.264, HEVC and AAC are covered by patent pools. ProRes is Apple's format;
FFmpeg's decoder is an independent implementation, not licensed by Apple.
Whether *you* need a licence depends on your country and use (personal,
commercial). A GPL editor can't settle that for everyone, so:

1. Film ships none of them, in any package (source, AppImage, Flatpak).
2. The **Codecs** window shows what this machine has.
3. For missing pieces it shows a notice per codec family. Only after you
   switch on "I've read the notice" does it show the install commands for
   your distribution, with a copy button.
4. Film never runs those commands, never downloads codecs, never phones home.

AC-3 (Blu-ray audio): its patents have expired. NVENC/NVDEC use NVIDIA's
proprietary driver; the GStreamer plugin talking to it is free software.

## Install commands Film shows

**Rocky / RHEL 10** (verified in a Rocky 10.3 container, 2026-12-19):
```
sudo dnf install -y epel-release
sudo dnf config-manager --set-enabled crb
sudo dnf install -y https://mirrors.rpmfusion.org/free/el/rpmfusion-free-release-$(rpm -E %rhel).noarch.rpm
sudo dnf install -y --allowerasing ffmpeg-libs
sudo dnf install -y gstreamer1-plugin-libav gstreamer1-plugins-bad-freeworld gstreamer1-plugins-ugly
```
RPM Fusion EL10 has no `gstreamer1-libav`; the plugin is EPEL's
`gstreamer1-plugin-libav`. It decodes H.264/HEVC/ProRes only with RPM
Fusion's full `ffmpeg-libs`. A Rocky desktop with GTK/GStreamer already has
EPEL's cut-down `libavcodec-free`, which blocks a plain install, hence
`--allowerasing` (it swaps `-free` for the full libraries). Without it the
plugin installs but `avdec_h264` never appears.

**Fedora:**
```
sudo dnf install -y https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm
sudo dnf swap -y ffmpeg-free ffmpeg --allowerasing
sudo dnf install -y gstreamer1-plugin-libav gstreamer1-plugins-bad-freeworld gstreamer1-plugins-ugly
```
**Debian / Ubuntu:** `sudo apt install gstreamer1.0-libav gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly`
**Arch:** `sudo pacman -S --needed gst-libav gst-plugins-bad gst-plugins-ugly`
**Flatpak:** `flatpak install flathub org.freedesktop.Platform.codecs-extra//25.08`

Check any time: `phosphor-film --check-codecs`.

## Graphics card drivers

The Codecs and GPU window finds the card and shows this advice
(package names checked 2026-12-24):

| | NVIDIA | AMD | Intel |
|---|---|---|---|
| Rocky / RHEL 10 | official guide | nothing available: processor | `intel-media-driver` (RPM Fusion nonfree) |
| Fedora | RPM Fusion's guide | `mesa-va-drivers-freeworld` (RPM Fusion) | `intel-media-driver` (RPM Fusion nonfree) |
| Debian | Debian's guide | `mesa-va-drivers` | `intel-media-va-driver` |
| Arch | Arch's guide | `mesa gst-plugin-va` | `intel-media-driver gst-plugin-va` |
