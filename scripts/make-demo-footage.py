#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
"""Draws the made-up footage seen in docs/screenshots, so no picture in the
store holds anyone else's material. Needs python3-cairocffi, opencv, numpy
and ffmpeg.   scripts/make-demo-footage.py OUTDIR"""
import math, random, subprocess, sys
from pathlib import Path
import cairocffi as cairo, cv2, numpy as np

W, H = 2112, 884
out = Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)


def new(stops, h=H):
    s = cairo.ImageSurface(cairo.FORMAT_RGB24, W, H); c = cairo.Context(s)
    g = cairo.LinearGradient(0, 0, 0, h)
    for t, (r, gg, b) in stops: g.add_color_stop_rgb(t, r / 255, gg / 255, b / 255)
    c.set_source(g); c.paint(); return s, c


def glow(c, x, y, r, col, a):
    g = cairo.RadialGradient(x, y, 0, x, y, r); k = [v / 255 for v in col]
    g.add_color_stop_rgba(0, *k, a); g.add_color_stop_rgba(.35, *k, a * .35); g.add_color_stop_rgba(1, *k, 0)
    c.set_source(g); c.paint()


def ridge(c, base, amp, col, seed, rough=.55, bottom=H):
    rnd = random.Random(seed); p = [0, 0]; a = amp
    while len(p) < 600:
        q = []
        for i in range(len(p) - 1): q += [p[i], (p[i] + p[i + 1]) / 2 + rnd.uniform(-a, a)]
        p = q + [p[-1]]; a *= rough
    c.move_to(0, bottom)
    for i, v in enumerate(p): c.line_to(W * i / (len(p) - 1), base - v)
    c.line_to(W, bottom); c.close_path(); c.set_source_rgb(*[v / 255 for v in col]); c.fill()


def fir(c, x, y, h, col):
    c.set_source_rgb(*[v / 255 for v in col]); c.move_to(x, y - h)
    n = 9
    for side in (1, -1):
        for i in (range(1, n + 1) if side == 1 else range(n, 0, -1)):
            w = h * .2 * i / n; yy = y - h + h * .95 * i / n
            pts = [(x + side * w, yy), (x + side * w * .55, yy - h * .012)]
            for q in (pts if side == 1 else pts[::-1]): c.line_to(*q)
    c.close_path(); c.fill()


def done(s, name, soft=0.0, grain=2.0, secs=14, dx=1):
    a = np.frombuffer(s.get_data(), np.uint8).reshape(H, W, 4)[:, :, :3].copy()
    small = cv2.GaussianBlur(cv2.resize(a, (W // 4, H // 4), interpolation=cv2.INTER_AREA), (0, 0), 9)
    a = cv2.addWeighted(a, .86, cv2.resize(small, (W, H)), .22, 0)   # a soft lens
    if soft: a = cv2.GaussianBlur(a, (0, 0), soft)
    n = np.random.default_rng(3).normal(0, grain, (H, W, 1)).astype(np.int16)
    cv2.imwrite(str(out / f"{name}.png"), np.clip(a.astype(np.int16) + n, 0, 255).astype(np.uint8))
    x = f"{W - 1920}*t/{secs}" if dx > 0 else f"{W - 1920}*(1-t/{secs})"
    subprocess.run(["ffmpeg", "-y", "-v", "error", "-loop", "1", "-framerate", "24", "-t", str(secs), "-i", out / f"{name}.png",
        "-f", "lavfi", "-t", str(secs), "-i", "anoisesrc=c=brown:r=48000:a=0.25,tremolo=f=0.2:d=0.7", "-vf", f"crop=1920:804:{x}:40",
        "-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-pix_fmt", "yuv420p", "-c:a", "aac", out / f"{name}.mp4"], check=True)


# 1. Bay at dawn
s, c = new([(0, (32, 42, 78)), (.38, (120, 98, 130)), (.56, (240, 160, 118)), (.62, (255, 206, 150))])
glow(c, 1330, 520, 700, (255, 196, 130), .75); glow(c, 1330, 520, 90, (255, 246, 220), 1)
for b, a, col, sd in ((500, 130, (150, 110, 128), 4), (540, 110, (104, 80, 108), 9), (570, 80, (60, 52, 80), 21)): ridge(c, b, a, col, sd)
g = cairo.LinearGradient(0, 580, 0, H)
for t, k in ((0, (222, 150, 118)), (.3, (120, 92, 112)), (1, (24, 28, 52))): g.add_color_stop_rgb(t, *[v / 255 for v in k])
c.rectangle(0, 580, W, H); c.set_source(g); c.fill()
r = random.Random(5)
for _ in range(900):
    y = 582 + 300 * r.random() ** 1.6; d = (y - 580) / 300; x = r.gauss(1330, 60 + 260 * d)
    c.set_source_rgba(1, .85, .62, .55 * (1 - d) + .08); c.rectangle(x, y, 10 + 60 * d, 1 + 2.5 * d); c.fill()
c.set_source_rgb(.07, .07, .12); c.move_to(620, 690); c.curve_to(660, 722, 800, 722, 850, 684); c.close_path(); c.fill()
c.move_to(735, 688); c.line_to(735, 470); c.line_to(742, 470); c.line_to(742, 688); c.fill()
c.move_to(748, 480); c.line_to(748, 668); c.line_to(836, 668); c.close_path(); c.fill(); c.move_to(729, 500); c.line_to(729, 668); c.line_to(660, 668); c.close_path(); c.fill()
done(s, "A001 Bay at dawn")

# 2. Lighthouse at dusk
s, c = new([(0, (16, 22, 50)), (.45, (58, 62, 104)), (.72, (196, 116, 110)), (.82, (244, 170, 120))])
for _ in range(160):
    c.set_source_rgba(1, 1, 1, r.random() * .7); c.arc(r.random() * W, r.random() * 380, r.random() * 1.6 + .4, 0, 7); c.fill()
c.rectangle(0, 712, W, H); c.set_source_rgb(.13, .15, .26); c.fill()
for _ in range(500):
    y = 714 + 170 * r.random(); c.set_source_rgba(.95, .62, .5, .16); c.rectangle(r.random() * W, y, 60, 1.5); c.fill()
L = (1420, 262)
for sx, ex, e1, e2 in ((-1, -200, 40, 330), (1, W + 200, 120, 320)):
    g = cairo.LinearGradient(L[0], 0, L[0] + sx * 1100, 0); g.add_color_stop_rgba(0, 1, .93, .72, .55); g.add_color_stop_rgba(1, 1, .93, .72, 0)
    c.move_to(*L); c.line_to(ex, e1); c.line_to(ex, e2); c.close_path(); c.set_source(g); c.fill()
ridge(c, 690, 26, (20, 22, 36), 8, .6)
c.move_to(900, H); c.curve_to(1080, 640, 1250, 610, 1420, 600); c.curve_to(1640, 596, 1800, 660, W, 640); c.line_to(W, H); c.close_path(); c.set_source_rgb(.06, .065, .11); c.fill()
g = cairo.LinearGradient(1375, 0, 1465, 0); g.add_color_stop_rgb(0, .82, .7, .7); g.add_color_stop_rgb(1, .3, .28, .4)
c.move_to(1372, 612); c.line_to(1392, 300); c.line_to(1448, 300); c.line_to(1468, 612); c.close_path(); c.set_source(g); c.fill_preserve(); c.save(); c.clip()
c.set_source_rgba(.55, .12, .14, .85)
for y in (350, 455, 560): c.rectangle(1360, y, 120, 48); c.fill()
c.restore(); c.set_source_rgb(.09, .09, .14); c.rectangle(1382, 288, 76, 14); c.fill(); c.move_to(1390, 238); c.line_to(1420, 206); c.line_to(1450, 238); c.close_path(); c.fill()
c.set_source_rgb(1, .95, .78); c.rectangle(1396, 240, 48, 48); c.fill(); glow(c, *L, 330, (255, 226, 160), .9)
c.set_source_rgb(.1, .1, .16); c.rectangle(1500, 548, 130, 62); c.fill(); c.move_to(1488, 550); c.line_to(1565, 508); c.line_to(1642, 550); c.close_path(); c.fill()
c.set_source_rgb(1, .78, .42); c.rectangle(1530, 566, 20, 24); c.rectangle(1580, 566, 20, 24); c.fill()
done(s, "A002 Lighthouse", dx=-1)

# 3. Forest in fog
s, c = new([(0, (176, 194, 190)), (.7, (214, 220, 206)), (1, (150, 166, 158))])
glow(c, 700, 240, 620, (255, 244, 206), .8)
for k, (col, base, hh, n) in enumerate((((172, 188, 184), 560, 250, 60), ((132, 154, 150), 640, 330, 46), ((84, 108, 106), 730, 430, 30), ((36, 54, 56), 900, 640, 15))):
    q = random.Random(40 + k)
    for i in range(n): fir(c, W * (i + q.random()) / n, base + q.uniform(-20, 20), hh * q.uniform(.65, 1.15), col)
    ridge(c, base - 10, 24, col, 60 + k)
    g = cairo.LinearGradient(0, base - 160, 0, base + 60); g.add_color_stop_rgba(0, .85, .88, .82, 0); g.add_color_stop_rgba(1, .85, .88, .82, .5 if k < 3 else .12); c.set_source(g); c.paint()
done(s, "A003 Forest path")

# 4. Night on the water
s, c = new([(0, (8, 12, 30)), (.6, (28, 44, 82)), (.7, (52, 74, 116))])
for _ in range(420):
    c.set_source_rgba(1, 1, 1, r.random() * .9); c.arc(r.random() * W, r.random() * 520, r.random() ** 3 * 2 + .4, 0, 7); c.fill()
glow(c, 560, 210, 420, (190, 210, 255), .55); c.set_source_rgb(.95, .96, 1); c.arc(560, 210, 44, 0, 7); c.fill()
ridge(c, 590, 70, (14, 20, 40), 33); c.rectangle(0, 610, W, H); c.set_source_rgb(.05, .08, .17); c.fill()
for _ in range(800):
    y = 612 + 270 * r.random() ** 1.5; d = (y - 610) / 270; c.set_source_rgba(.8, .87, 1, .5 * (1 - d) + .06); c.rectangle(r.gauss(560, 40 + 200 * d), y, 8 + 50 * d, 1 + 2 * d); c.fill()
done(s, "A004 Night crossing", dx=-1)

# The lighthouse as an anamorphic lens would record it (1.6x), flat like V-Log.
subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", out / "A002 Lighthouse.mp4", "-vf", "scale=1200:804,curves=all='0/0.16 0.5/0.47 1/0.76',eq=saturation=0.55", "-c:v", "libx264", "-crf", "18", "-c:a", "copy", out / "A005 Lighthouse 1.6x.mp4"], check=True)
