# Recording from a capture card

**Record from capture card** (under the viewer) records picture and sound
from an HDMI capture card, a webcam or any camera Linux sees as a video
device, with the anamorphic desqueeze shown live.

## Steps
1. Plug the camera's HDMI into the card (on Petra: the 4K30 PCIe card).
2. Open **Record from capture card**. Film lists every video source and
   its modes (best first: biggest picture, highest frame rate, raw before
   MJPEG). Sound sources are listed too; Film pre-selects one whose name
   matches the card or says HDMI/capture.
3. Pick the **lens**: the project lens is pre-selected if you set one, then
   My lenses, then common factors, plus **Exact factor** for odd glass.
4. The preview shows the picture desqueezed, live.
5. **● Record**. The timer and file size count up; the meter shows sound.
6. **■ Stop**. The file is finished cleanly and (by default) lands on the
   end of the Video track, already desqueezed.

From a terminal, `phosphor-film --list-capture-devices` shows what Film sees.

## Two ways to record

| | Keep the original (default) | Bake the desqueeze in |
|---|---|---|
| Recorded picture | The card's frames, untouched (squeezed) | Already stretched (and cropped if the lens settings crop) |
| Desqueeze happens | On the timeline, once, at export | While recording |
| Lens stored in file | Yes (comment tag `phosphor-film:desqueeze=…`) | No (nothing left to do) |
| Use for | Editing in Film: one resample, best quality | Files going straight to other apps |
| Cost | None | GPU (CUDA) with NVENC when nothing is cropped, otherwise CPU |

Why default to the original: stretching while recording and again for
delivery would resample twice; keeping the original means the only resize
is the final one, and the file still opens correctly in Film anywhere,
because the lens travels inside it.

## The live preview costs nothing
The preview isn't resized by GStreamer: GTK draws the picture into a frame
of the desqueezed shape on the GPU. Changing the lens while previewing is
instant.

## Files
- `~/Videos/Phosphor Film/Captures/capture-YYYYMMDD-HHMMSS.mkv` (change in the window).
- Matroska: a recording cut short by a crash or pulled cable is still readable (MP4 isn't).
- Video: NVENC HEVC, else NVENC H.264, x264, x265, openh264, at near-lossless
  constant quality (NVENC CQ 19, x264 quantizer 18). Width over 4096 (baked
  6K anamorphic) needs HEVC.
- Sound: FLAC 48 kHz stereo (lossless, free).

## Limits in 0.1.1
- One device at a time; no multi-cam yet.
- The card must deliver raw video or MJPEG (all common HDMI cards do).
- Flatpak needs device access (`--device=all`, already in the manifest).
- Not yet run against real hardware: the pipeline is tested with
  GStreamer test sources standing in for a card (raw and MJPEG), sound
  included. First real test: Petra's capture card.
