#!/usr/bin/env python3
"""Bake DejaVu Sans Bold into q2/src/font.bin: for each size, 95 records of
(offset u32, w, h, x, y, step: i16) then coverage bytes. usage: font.py FONT.ttf OUT"""
import struct, sys
from PIL import Image, ImageDraw, ImageFont
out = b""
for size in (13, 18):
    f = ImageFont.truetype(sys.argv[1], size); rec = b""; data = b""
    for c in map(chr, range(32, 127)):
        x0, y0, x1, y1 = f.getbbox(c, anchor="ls"); w, h = max(0, x1 - x0), max(0, y1 - y0)
        rec += struct.pack("<Ihhhhh", len(data), w, h, x0, y0, round(f.getlength(c)))
        if w and h:
            im = Image.new("L", (w, h)); ImageDraw.Draw(im).text((-x0, -y0), c, 255, font=f, anchor="ls"); data += im.tobytes()
    out += struct.pack("<I", len(rec) + len(data)) + rec + data
open(sys.argv[2], "wb").write(out)
