/* See q2_lang.h. The .q2l format is described in tools/langpack.py. */
#include "q2_lang.h"

typedef unsigned char byte;

static byte file[Q2L_FILE_MAX];
static unsigned size_of_file, texts, sizes;

static unsigned u16(unsigned at) { return file[at] | (unsigned)file[at + 1] << 8; }
static unsigned u32at(unsigned at) { return u16(at) | u16(at + 2) << 16; }

static int same(const char *a, const char *b)
{
    while (*a && *a == *b)
        ++a, ++b;
    return *a == *b;
}

static int join(char *to, unsigned cap, const char *a, const char *b, const char *c, const char *d)
{
    const char *part[4] = {a, b, c, d};
    unsigned n = 0;
    for (int i = 0; i < 4; ++i)
        for (const char *p = part[i]; *p; ++p) {
            if (n + 1 >= cap)
                return 0;
            to[n++] = *p;
        }
    to[n] = 0;
    return 1;
}

static int blank(char c) { return c == ' ' || c == '\t' || c == '\r'; }

/* LANG under [Q2POD]; the text is changed in place. */
static int language(char *text, char code[12])
{
    int section = 0;
    for (char *line = text; *line;) {
        char *end = line;
        while (*end && *end != '\n')
            ++end;
        char *next = *end ? end + 1 : end;
        while (end > line && blank(end[-1]))
            --end;
        *end = 0;
        while (blank(*line))
            ++line;
        if (*line == '[') {
            section = same(line, "[Q2POD]");
        } else if (section && line[0] == 'L' && line[1] == 'A' && line[2] == 'N' && line[3] == 'G') {
            line += 4;
            while (blank(*line))
                ++line;
            if (*line == '=') {
                ++line;
                while (blank(*line))
                    ++line;
                int n = 0;
                for (; line[n]; ++n) {
                    char c = line[n];
                    if (n == 11 || !((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_'))
                        return 0;
                    code[n] = c;
                }
                code[n] = 0;
                return n >= 2;
            }
        }
        line = next;
    }
    return 0;
}

static int ends(unsigned at) /* a text that ends inside the file */
{
    while (at < size_of_file)
        if (!file[at++])
            return 1;
    return 0;
}

/* Every offset is checked once here, so drawing needs no checks. */
static int sound(void)
{
    if (size_of_file < 8 || file[0] != 'Q' || file[1] != '2' || file[2] != 'L' || file[3] != '1')
        return 0;
    texts = u16(4);
    sizes = file[6];
    if (!texts || !sizes || 8 + texts * 8 + sizes * 8 > size_of_file)
        return 0;
    for (unsigned i = 0; i < texts; ++i)
        if (!ends(u32at(8 + i * 8)) || !ends(u32at(12 + i * 8)))
            return 0;
    for (unsigned i = 0; i < sizes; ++i) {
        unsigned at = 8 + texts * 8 + i * 8, count = u16(at + 2), glyphs = u32at(at + 4);
        if (!count || glyphs > size_of_file || count * 12 > size_of_file - glyphs)
            return 0;
        for (unsigned g = 0; g < count; ++g) {
            unsigned rec = glyphs + g * 12, pixels = u32at(rec + 8);
            unsigned bytes = (file[rec + 2] * file[rec + 3] + 1u) / 2;
            if (pixels > size_of_file || bytes > size_of_file - pixels)
                return 0;
        }
    }
    return 1;
}

int q2l_init(q2l_reader read, const char *data_dir, const char *lang_dir)
{
    char path[640], code[12];
    texts = sizes = size_of_file = 0;
    if (!join(path, sizeof path, data_dir, "/config.ini", "", ""))
        return 0;
    long n = read(path, file, sizeof file - 1);
    if (n <= 0 || n >= (long)sizeof file)
        return 0;
    file[n] = 0;
    if (!language((char *)file, code))
        return 0;
    if (!join(path, sizeof path, data_dir, "/q2-lang-", code, ".tsv") || read(path, file, 1) < 1)
        return 0;
    if (!join(path, sizeof path, lang_dir, "/", code, ".q2l"))
        return 0;
    n = read(path, file, sizeof file);
    if (n <= 0 || n >= (long)sizeof file) /* a full buffer is a file cut short */
        return 0;
    size_of_file = (unsigned)n;
    if (sound())
        return 1;
    texts = sizes = 0;
    return 0;
}

const char *q2l_tr(const char *english)
{
    for (unsigned i = 0; i < texts; ++i)
        if (same((const char *)file + u32at(8 + i * 8), english))
            return (const char *)file + u32at(12 + i * 8);
    return 0;
}

static unsigned next_code(const char **text)
{
    const byte *p = (const byte *)*text;
    unsigned c = *p++;
    int more = c >= 0xf0 ? 3 : c >= 0xe0 ? 2 : c >= 0xc0 ? 1 : 0;
    if (more)
        c &= 0x3fu >> more;
    while (more-- && (*p & 0xc0) == 0x80)
        c = c << 6 | (*p++ & 0x3fu);
    *text = (const char *)p;
    return c;
}

static unsigned size_at(int size) { return 8 + texts * 8 + (unsigned)size * 8; }

static unsigned glyph(int size, unsigned code)
{
    unsigned at = size_at(size), low = 0, high = u16(at + 2), first = u32at(at + 4);
    while (low < high) {
        unsigned middle = (low + high) / 2, here = u16(first + middle * 12);
        if (here == code)
            return first + middle * 12;
        if (here < code)
            low = middle + 1;
        else
            high = middle;
    }
    return 0;
}

int q2l_width(const char *text, int size)
{
    int width = 0;
    while (sizes && *text) {
        unsigned rec = glyph(size, next_code(&text));
        width += rec ? file[rec + 6] : 0;
    }
    return width;
}

int q2l_height(int size) { return sizes ? file[size_at(size) + 1] : 0; }

int q2l_fit(const char *text, int px, int max_w)
{
    /* Largest first in the file. */
    for (int i = 0; i < (int)sizes; ++i)
        if (file[size_at(i)] <= px && q2l_width(text, i) <= max_w)
            return i;
    return sizes ? (int)sizes - 1 : 0;
}

void q2l_draw(const char *text, int size, int x, int y, q2l_put put, void *ctx)
{
    while (sizes && *text) {
        unsigned rec = glyph(size, next_code(&text));
        if (!rec)
            continue;
        unsigned w = file[rec + 2], h = file[rec + 3], pixels = u32at(rec + 8);
        int left = x + (signed char)file[rec + 4], top = y + (signed char)file[rec + 5];
        for (unsigned i = 0; i < w * h; ++i) {
            unsigned a = file[pixels + i / 2] >> (i % 2 * 4) & 15u;
            if (a)
                put(ctx, left + (int)(i % w), top + (int)(i / w), a * 17u);
        }
        x += file[rec + 6];
    }
}
