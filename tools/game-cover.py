#!/usr/bin/env python3
"""Draw Brick Rally's cover. usage: game-cover.py FONT.ttf OUT"""
import sys
from PIL import Image, ImageDraw, ImageFont
S = 4; N = 296 * S
im = Image.new("RGB", (1, 256)); im.putdata([(20 + 40 * i // 255, 28 + 8 * i // 255, 62 + 40 * i // 255) for i in range(256)]); im = im.resize((N, N))
d = ImageDraw.Draw(im)
def bar(x, y, w, h, c, r=4):
    d.rounded_rectangle([(x + 3) * S, (y + 4) * S, (x + w + 3) * S, (y + h + 4) * S], r * S, fill=(12, 14, 34))
    d.rounded_rectangle([x * S, y * S, (x + w) * S, (y + h) * S], r * S, fill=c)
    d.rounded_rectangle([x * S, y * S, (x + w) * S, (y + h * .4) * S], r * S, fill=tuple(v + (255 - v) // 3 for v in c))
rows = [(236, 84, 82), (244, 150, 60), (246, 208, 76), (92, 200, 124)]
for r, c in enumerate(rows):
    for k in range(6):
        if (r, k) not in ((3, 3), (3, 4), (2, 4)): bar(13 + k * 46, 18 + r * 25, 41, 19, c)
for (x, y), r, c in zip(((152, 186), (164, 168), (176, 150), (188, 132)), (5, 7, 9, 12), ((92, 72, 96), (150, 120, 104), (220, 180, 120), (255, 255, 255))):
    d.ellipse([(x - r) * S, (y - r) * S, (x + r) * S, (y + r) * S], fill=c)
bar(98, 204, 100, 16, (230, 234, 244), 8)
f = ImageFont.truetype(sys.argv[1], 34 * S)
for dx, dy, c in ((2 * S, 3 * S, (12, 14, 34)), (0, 0, (255, 255, 255))): d.text((N // 2 + dx, 257 * S + dy), "BRICK RALLY", c, font=f, anchor="mm")
im.resize((296, 296), Image.LANCZOS).save(sys.argv[2], "PNG")
