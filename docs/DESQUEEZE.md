# Anamorphic desqueeze

An anamorphic lens squeezes the picture sideways by a fixed factor. The
camera records it squeezed; Film stretches it back.

## The settings

| Setting | What it means |
|---|---|
| **Shot in** | The camera's image area for this clip: Full frame, or Super 35 / APS-C (the Lumix APS-C crop, 1.5×). |
| **Lens covers** | What the lens's image circle covers. Drives the auto-crop below. A Super 35 lens that covers more: set Full frame and trim by hand. |
| **Scale for this lens** | The menu at the top of the clip: normal lens, *Measure it*, *My lenses*, Sirui's lenses, plain factors. Sets the squeeze, *Lens covers* and the corner trim together. |
| **Exact squeeze** | Anything from 1.01× to 3.00× in 0.005 steps, for odd lenses, adapters and projection lenses. |
| **Make it** | *Wider* keeps every recorded line (normal). *Shorter* keeps the recorded width (smaller files). |
| **Crop to** | Trim the result to a delivery shape: 2.76, 2.40, 2.39, 2.35, 2:1, 1.85, 16:9. |
| **Trim dark corners** | 0–40% for lenses that vignette a little. |

## Measuring a lens
The number on a lens is rounded, and some change up close. To find the real one:

1. Film something round, flat on to the camera, near the middle of the frame,
   at the distance you usually work: a plate, a lens cap, a ball.
2. Put the playhead on a sharp frame and pick **Measure it from this clip…**
3. Drag the oval's sides close to its edge, press **Snap to edges**, check it
   sits right, then **Use and save the lens…**

A plate seen at an angle is an oval already and gives a wrong number.
If your lens changes with distance, save one entry for near and one for far.

## The maths (`desqueeze.rs`)

Given a recorded W×H frame:

1. **S35 lens on full-frame footage**: keep the centre W/1.5 × H/1.5
   (the dark corners are outside the Super 35 circle).
2. **Vignette trim** v: keep (1−v) of the width and height.
3. **Desqueeze** f: Wider → (w·f) × h. Shorter → w × (h/f).
4. **Crop to** aspect a: trim the wider dimension so width/height = a.
5. Sizes rounded to even numbers (encoders need them).

Examples (tested): 3840×2160 at 1.33× → 5106×2160 (2.36:1).
6K open gate 5952×3968 at 2.0× cropped to 2.39 → 9484×3968, the centre of
the 3:1 image. Encoders cap width (H.264 4096, HEVC 8192), so export
scales down keeping the shape.

**Make the whole film this shape** sets the project canvas from a clip.
Clips with other shapes (a spherical B-camera, a phone clip) are fitted
into it.

## Seamless workflow (0.1.1)
- **The film follows your first clip.** Until you pick a shape yourself, the
  film's shape is the first video clip's shape *after* desqueeze. Set 1.33x
  on it and the film becomes 2.36:1 at once (a note says so).
- **Lens question on import.** 4:3 and 3:2 (open gate) clips are usually
  anamorphic, so Film asks once, offering My lenses and common factors.
  "Use this lens for every new clip" makes it the project lens. One
  question per batch of files.
- **Project lens.** New video clips arrive desqueezed. Set it from the
  question, or a clip's "Use for every new clip".
- **Use on N other clips recorded at W×H**: one click for the rest of the shoot.
- **Lens in the file.** Captures carry the lens in a comment tag; Film reads
  it on import (order: file tag, project lens, question).
- **As recorded** (under the viewer): A/B the squeezed original against the
  desqueezed result.
- **Frame lines**: 2.76, 2.40, 2.39, 2.35, 2:1, 1.85, 16:9, 4:3 drawn over
  the picture, with the outside dimmed.
- **Keep recorded pixels** (Export): see EXPORT.md.

Phosphor can do it in one line: `{"cmd":"desqueeze_all","factor":1.33}`.

## My lenses
Name, factor, coverage, corner trim and notes, saved in
`~/.config/phosphor-film/settings.json`, offered on every clip.

## Desqueeze a folder (0.3.0)
Menu, or the welcome panel: **Desqueeze a folder of clips**. Pick the folder,
the lens, how the camera was set (full frame or Super 35 crop), what it was
filmed in (normal, V-Log, HLG, S-Log3) and how to save (MP4 H.264, or MKV
HEVC 10-bit). Every video in the folder (not its sub-folders) is saved again
at its real shape in a `Desqueezed` folder beside the originals, named
`NAME_desqueezed`. Your files are never changed, and a result is never
written over: a second run gives `-2`. Stop at any time; nothing half-made is
left. It is the same desqueeze and export as the timeline (`batch.rs`).
