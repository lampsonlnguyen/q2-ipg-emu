#!/usr/bin/env python3
"""Compile lang/<code>.tsv into lang/<code>.q2l for q2/c/q2_lang.c.

    langpack.py build [code ...]   write the .q2l files (needs Pillow with Raqm, and the fonts)
    langpack.py check              each .q2l is current and no text is missing (needs nothing)

A table is Q2 Pod's own language format: "# <name>", then key<TAB>English<TAB>translation.
lang/texts.txt lists the app's English texts: text<TAB>largest px<TAB>width it must fit in<TAB>lines at
most. A longer translation is wrapped here, with a newline between its lines: at spaces, at U+200B (which
is then dropped) and between Chinese and Japanese characters.
Its first line is "# sizes" and the pixel sizes to render, largest first.

.q2l, little endian: "Q2L1", u16 texts, u8 sizes, u8 0; per text u32 English, u32 translation
(offsets of NUL-ended UTF-8); per size u8 px, u8 line height, u16 glyphs, u32 offset of its glyphs;
a glyph is u16 code, u8 w, h, i8 left, top, u8 advance, u8 0, u32 offset of its 4-bit pixels, sorted
by code. The last 8 bytes are a hash of the table and texts.txt. A Thai or Vietnamese letter with its
marks is one glyph, at a private-use code; Arabic is joined and put in visual order here."""
import hashlib, os, struct, sys, unicodedata

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
LANG = os.path.join(ROOT, 'lang')
CJK = '/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc'
LATIN = '/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf'
FONTS = {'ja': (CJK, 0), 'ko': (CJK, 1), 'zh_CN': (CJK, 2), 'zh_HK': (CJK, 4),
         'th': ('/usr/share/fonts/opentype/tlwg/Loma-Bold.otf', 0),
         'ar': ('/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf', 0)}


def texts():
    lines = open(os.path.join(LANG, 'texts.txt'), encoding='utf-8').read().splitlines()
    want = [line.split('\t') for line in lines[1:] if line]
    return [int(n) for n in lines[0].split()[2:]], [(t, int(px), int(w), int(n)) for t, px, w, n in want]


def table(code):
    out = {}
    for line in open(os.path.join(LANG, code + '.tsv'), encoding='utf-8').read().splitlines()[1:]:
        key, english, translation = line.split('\t')
        out[english] = unicodedata.normalize('NFC', translation)
    return out


def stamp(code):
    h = hashlib.sha256()
    for name in (code + '.tsv', 'texts.txt'):
        h.update(open(os.path.join(LANG, name), 'rb').read().replace(b'\r', b''))
    return h.digest()[:8]


def clusters(text):
    out = []
    for ch in text:
        if out and (unicodedata.combining(ch) or unicodedata.category(ch) == 'Mn' or ch == '\u0e33'):
            out[-1] += ch
        else:
            out.append(ch)
    return out


def pieces(text):
    """What a line can be broken into: (piece, a space goes before it)."""
    out, space, new = [], False, True
    for ch in text:
        if ch in ' \u200b':
            space, new = ch == ' ', True
            continue
        wide = ord(ch) >= 0x2e80 and not 0xac00 <= ord(ch) < 0xd7a4
        # no line starts with closing punctuation, or ends with an opening bracket
        if out and not new and (not wide or ch in '\u3001\u3002\uff09\uff1a\u30fc\u30e3\u30e5\u30e7\u30c3' or out[-1][0][-1] in '\uff08.'):
            if not (not wide and ord(out[-1][0][-1]) >= 0x2e80):
                out[-1][0] += ch
                continue
        out.append([ch, space and bool(out)])
        space, new = False, False
    return out


def wrap(text, font, width, most):
    if font.getlength(text.replace('\u200b', '')) <= width:
        return [text.replace('\u200b', '')]
    lines = ['']
    for piece, space in pieces(text):
        longer = lines[-1] + (' ' if space and lines[-1] else '') + piece
        if lines[-1] and font.getlength(longer) > width:
            lines.append(piece)
        else:
            lines[-1] = longer
    return lines if len(lines) <= most else [text.replace('\u200b', '')]


def build(code):
    from PIL import Image, ImageDraw, ImageFont
    px_sizes, wanted = texts()
    tr = table(code)
    path, index = FONTS.get(code, (LATIN, 0))
    for english, px, width, most in wanted:
        if english not in tr:
            sys.exit(f'{code}: no line for {english!r}')
        for p in [p for p in px_sizes if p <= px]: # smaller only when it takes that
            font = ImageFont.truetype(path, p, index=index, layout_engine=ImageFont.Layout.RAQM)
            lines = wrap(tr[english], font, width - 4, most)
            if all(font.getlength(l) <= width - 4 for l in lines):
                break
        tr[english] = '\n'.join(lines)
    if code == 'ar':
        import arabic_reshaper
        from bidi.algorithm import get_display
        tr = {e: '\n'.join(get_display(arabic_reshaper.reshape(l), base_dir='R') for l in t.split('\n')) for e, t in tr.items()}
    private, lines = {}, []
    for english, px, width, _ in wanted:
        line = ''
        for c in clusters(tr[english]):
            line += c if len(c) == 1 and ord(c) < 0x10000 else private.setdefault(c, chr(0xe000 + len(private)))
        lines.append((english, line, px, width))
    codes = {ch: ch for _, line, _, _ in lines for ch in line if ch != '\n'}
    codes.update({v: k for k, v in private.items()})
    head = 8 + 8 * len(lines) + 8 * len(px_sizes)
    blob, text_at = bytearray(), []
    for english, line, _, _ in lines:
        pair = []
        for s in (english, line):
            pair.append(head + len(blob))
            blob += s.encode() + b'\0'
        text_at.append(pair)
    size_at, advances = [], {}
    for px in px_sizes:
        font = ImageFont.truetype(path, px, index=index, layout_engine=ImageFont.Layout.RAQM)
        ascent = max(-font.getbbox(s, anchor='ls')[1] for s in codes.values())
        descent = max(font.getbbox(s, anchor='ls')[3] for s in codes.values())
        glyphs = []
        for ch, s in sorted(codes.items()):
            advance = round(font.getlength(s))
            x0, y0, x1, y1 = font.getbbox(s, anchor='ls')
            image = Image.new('L', (max(1, x1 - x0), max(1, y1 - y0)))
            ImageDraw.Draw(image).text((-x0, -y0), s, font=font, fill=255, anchor='ls')
            box = image.getbbox()
            if not box:
                if s.strip():
                    sys.exit(f'{code}: the font has no {s!r}')
                glyphs.append((ch, 0, 0, 0, 0, advance, b''))
                continue
            image = image.crop(box)
            v = [min(15, (p + 8) // 17) for p in image.tobytes()] + [0]
            packed = bytes(v[i] | v[i + 1] << 4 for i in range(0, len(v) - 1, 2))
            glyphs.append((ch, image.width, image.height, x0 + box[0], ascent + y0 + box[1], advance, packed))
            advances[px, ch] = advance
        advances.update({(px, g[0]): g[5] for g in glyphs})
        pixels = bytearray()
        records = bytearray()
        first = head + len(blob)
        after = first + 12 * len(glyphs)
        for ch, w, h, left, top, advance, packed in glyphs:
            records += struct.pack('<HBBbbBBI', ord(ch), w, h, left, top, advance, 0, after + len(pixels))
            pixels += packed
        size_at.append((px, ascent + descent, len(glyphs), first))
        blob += records + pixels
    bad = 0
    for english, line, px, width in lines:
        fits = [p for p in px_sizes if p <= px and all(sum(advances[p, ch] for ch in l) <= width for l in line.split('\n'))]
        if not fits:
            bad += 1
            print(f'{code}: {english!r} is too wide: '
                  f'{max(sum(advances[px_sizes[-1], ch] for ch in l) for l in line.split(chr(10)))} of {width}')
    out = struct.pack('<4sHBB', b'Q2L1', len(lines), len(px_sizes), 0)
    out += b''.join(struct.pack('<II', *p) for p in text_at)
    out += b''.join(struct.pack('<BBHI', *s) for s in size_at) + bytes(blob) + stamp(code)
    open(os.path.join(LANG, code + '.q2l'), 'wb').write(out)
    return bad


def check():
    _, wanted = texts()
    bad = 0
    codes = sorted(f[:-4] for f in os.listdir(LANG) if f.endswith('.tsv'))
    for code in codes:
        lacks = [e for e, *_ in wanted if not table(code).get(e)]
        path = os.path.join(LANG, code + '.q2l')
        current = os.path.exists(path) and open(path, 'rb').read()[-8:] == stamp(code)
        if lacks or not current:
            bad = 1
            print(f'{code}: ' + (f'no line for {lacks}' if lacks else 'run tools/langpack.py build'))
    print(f'{len(codes)} languages, {len(wanted)} texts')
    return bad


if __name__ == '__main__':
    if sys.argv[1:2] == ['build']:
        names = sys.argv[2:] or sorted(f[:-4] for f in os.listdir(LANG) if f.endswith('.tsv'))
        sys.exit(1 if sum(build(n) for n in names) else 0)
    sys.exit(check())
