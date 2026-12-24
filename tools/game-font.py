#!/usr/bin/env python3
"""Bake DejaVu Sans Bold into homebrew/font.h for the built-in game: two sizes, 4-bit
coverage, a pair of pixels a byte. usage: game-font.py FONT.ttf OUT"""
import sys
from PIL import Image, ImageDraw, ImageFont
out = ["/* Made by tools/game-font.py from DejaVu Sans Bold (q2/FONT-LICENSE). */",
       "typedef struct { unsigned short at; signed char w, h, x, y, step; } Glyph;"]
for tag, size, chars in (("small", 12, range(32, 127)), ("big", 25, range(32, 91))):
    f = ImageFont.truetype(sys.argv[1], size); rec, data = [], []
    for c in map(chr, chars):
        x0, y0, x1, y1 = f.getbbox(c, anchor="ls"); w, h = max(0, x1 - x0), max(0, y1 - y0)
        rec.append(f"{{{len(data)},{w},{h},{x0},{y0},{round(f.getlength(c))}}}")
        if w and h:
            im = Image.new("L", (w, h)); ImageDraw.Draw(im).text((-x0, -y0), c, 255, font=f, anchor="ls"); px = im.tobytes()
            for y in range(h):
                row = [p >> 4 for p in px[y * w:y * w + w]] + [0]
                data += [row[i] | row[i + 1] << 4 for i in range(0, w, 2)]
    out.append(f"static const Glyph {tag}_glyphs[] = {{{','.join(rec)}}};")
    out.append(f"static const unsigned char {tag}_ink[] = {{")
    out += [",".join(map(str, data[i:i + 40])) + "," for i in range(0, len(data), 40)] + ["};"]
open(sys.argv[2], "w").write("\n".join(out) + "\n")
