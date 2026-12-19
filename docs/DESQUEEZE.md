# Anamorphic desqueeze

An anamorphic lens squeezes the picture sideways by a fixed factor. The
camera records it squeezed; Film stretches it back.

## The settings

| Setting | What it means |
|---|---|
| **Shot in** | The camera's image area for this clip: Full frame, or Super 35 / APS-C (the Lumix APS-C crop, 1.5×). |
| **Lens covers** | What the lens's image circle covers. Picks the preset list and drives the auto-crop below. |
| **Squeeze** | Off, a preset, or one of *My lenses*. FF presets: 1.25, 1.33, 1.5, 1.6, 1.65, 1.8, 2.0. S35 presets: 1.33, 1.35, 1.5, 1.55, 1.6, 1.8, 2.0. |
| **Exact factor** | Anything from 1.01× to 3.00× in 0.01 steps, for odd lenses, adapters and projection lenses. |
| **Make it** | *Wider* keeps every recorded line (normal). *Shorter* keeps the recorded width (smaller files). |
| **Crop to** | Trim the result to a delivery shape: 2.76, 2.40, 2.39, 2.35, 2:1, 1.85, 16:9. |
| **Trim dark corners** | 0–40% for lenses that vignette a little. |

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

## My lenses
Name, factor, coverage, corner trim and notes, saved in
`~/.config/phosphor-film/settings.json`, offered on every clip.
