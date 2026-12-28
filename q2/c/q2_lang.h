/* q2_lang.h: a card app's text in the language Q2 Pod is set to. No libc needed.
 *
 * Q2 Pod's language is LANG under [Q2POD] in /mnt/data/config.ini, and it counts only while the
 * firmware's own copy of it, /mnt/data/q2-lang-<code>.tsv, is there (Q2 Pod's docs/internals.md,
 * Languages). Anything else is English. The app has no language setting of its own.
 *
 * The app's texts are lang/<code>.q2l in its folder, compiled from lang/<code>.tsv by
 * tools/langpack.py: the translations and the glyphs they need, so no script depends on a font in
 * the app or on the Q2. No file, a damaged file or a text it lacks: English, drawn as before. */
#ifndef Q2_LANG_H
#define Q2_LANG_H

enum { Q2L_FILE_MAX = 192 * 1024 };

/* Reads at most cap bytes of a file. The count read, or below 0 when it can't be opened. */
typedef long (*q2l_reader)(const char *path, void *to, unsigned long cap);

/* data_dir: "/mnt/data". lang_dir: "<app folder>/lang". Returns 1 with a language, 0 for English. */
int q2l_init(q2l_reader read, const char *data_dir, const char *lang_dir);

/* The translation of an English text, or 0 when the app should draw its English itself. */
const char *q2l_tr(const char *english);

/* The largest size, at most px, at which a translation fits max_w (else the smallest there is). */
int q2l_fit(const char *text, int px, int max_w);
int q2l_width(const char *text, int size);
int q2l_height(int size);                                   /* its line, ascenders to descenders */

/* Calls put for each pixel with ink, alpha 1-255. x, y: the line's top left. */
typedef void (*q2l_put)(void *ctx, int x, int y, unsigned alpha);
void q2l_draw(const char *text, int size, int x, int y, q2l_put put, void *ctx);

/* An 0xRRGGBB colour over a pixel. */
static inline unsigned q2l_blend(unsigned under, unsigned color, unsigned alpha)
{
    unsigned rb = ((color & 0xff00ffu) * alpha + (under & 0xff00ffu) * (255u - alpha) + 0x800080u) >> 8;
    unsigned g = ((color & 0xff00u) * alpha + (under & 0xff00u) * (255u - alpha) + 0x8000u) >> 8;
    return alpha >= 255u ? 0xff000000u | color : 0xff000000u | (rb & 0xff00ffu) | (g & 0xff00u);
}

#endif
