#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
"""Render data/icons/symbolic/*.svg to the PNGs that src/icons.rs builds in.
Needs cairosvg (pip install cairosvg). Run after changing an icon."""
import pathlib
import cairosvg

here = pathlib.Path(__file__).resolve().parent.parent / "data/icons/symbolic"
for svg in sorted(here.glob("*.svg")):
    for px in (16, 32):
        cairosvg.svg2png(url=str(svg), write_to=str(svg.with_name(f"{svg.stem}-{px}.png")),
                         output_width=px, output_height=px)
