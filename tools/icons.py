#!/usr/bin/env python3
"""App icons: a play arrow inside a wheel. usage: icons.py OUTDIR"""
import pathlib, sys
from PIL import Image, ImageDraw
out = pathlib.Path(sys.argv[1])
def icon(n, plain=False):
    s = n * 4; im = Image.new("RGBA", (s, s), (0, 0, 0, 0)); d = ImageDraw.Draw(im); w = (255, 255, 255, 255)
    if not plain: d.rounded_rectangle([0, 0, s - 1, s - 1], s // 5, fill=(38, 92, 196, 255))
    d.ellipse([s * .14, s * .14, s * .86, s * .86], outline=w, width=max(4, s // 11))
    d.polygon([(s * .42, s * .35), (s * .42, s * .65), (s * .67, s * .5)], fill=w)
    return im.resize((n, n), Image.LANCZOS)
icon(52).save(out / "icon.png"); icon(40).save(out / "icon-40.png"); icon(96, True).save(out / "pane.png")
