# Licensing

**L1 — GPL-3.0-or-later** for all of Phosphor Film's own code, like the rest of the Phosphor suite.
**L2 — Copyright:** Dennis Walter Godowsky, personally (not the LLC).
**L3 — Names and icon** ("Phosphor", "Phosphor Film", the PF clapperboard icon) are trademarks; the GPL covers code, not names. Forks must rename. TRADEMARKS.md.
**L4 — Rust crates:** all MIT/Apache-2.0/MPL-2.0 or similar, checked against an allow-list by `build-aux/gen-third-party.sh` on every CI run. List: THIRD-PARTY.md.
**L5 — gst-plugin-gtk4** (MPL-2.0) is compiled in, with a one-line patch kept in `third_party/` as source (MPL-2.0 asks for that); MPL-2.0 is GPL-compatible (its section 3.3).
**L6 — GStreamer and GES** (LGPL-2.1-or-later) are linked dynamically. The AppImage carries an unmodified, replaceable GES (THIRD-PARTY.md explains how to swap it).
**L7 — No codecs are distributed** (docs/CODECS.md). Film only detects them and shows commands behind an opt-in notice.
**L8 — NVIDIA:** the proprietary driver is the user's; Film never ships or links it directly (GStreamer's nvcodec plugin loads it at run time).
**L9 — Icon** is original artwork made for this project (SVG in data/icons), GPL-3.0-or-later as part of the project and under the trademark notice.
**L10 — Test media** in the tests is generated at run time (test patterns, synthetic noise and claps); no third-party footage or LUTs are in the repository.
**L12 — Sound effects and backgrounds** built into Film are made by its own code (`src/library.rs`). Use what they produce in your films freely, no credit needed.
**L13 — Speech and language engines and models** are never shipped. Film runs what the user installed; each model has its own licence.
**L11 — Fonts:** titles use the fonts installed on your system; Film bundles none in 0.1.

## Glossary
- **GPL-3.0-or-later**: you may use, study, share and change the program; if you distribute it (or a changed version) you must pass on the same freedoms and the source.
- **LGPL**: like the GPL for libraries, but programs may link to them under their own terms as long as users can swap the library.
- **MPL-2.0**: file-level copyleft; compatible with the GPL.
- **Patent pool**: a group licensing patents on a format (H.264, HEVC, AAC). Separate from copyright: free software can still implement a patented format.
