/* Brick Rally: an original brick game in the iPod's eapp format, shipped with
 * the app so there is something to play before any other game is copied. The
 * wheel (or Previous and Next held) moves the bat, Centre serves, Menu or
 * Play/Pause pauses. Pictures and sounds are all made here. */
typedef unsigned int u32;
typedef unsigned short u16;
typedef unsigned char u8;
#ifndef HOST
#define FB ((volatile u32 *)0x14020000)
#endif
#include "font.h"
enum { W = 320, H = 240, TOP = 22, COLS = 12, ROWS = 8, CELL_W = 25, CELL_H = 13, LEFT = 10, HIGH = 40, BAT_Y = 221, BAT_H = 8, R = 3, BALLS = 4, BITS = 64, DROPS = 4, LEVELS = 12 };
extern u32 input_poll(u32 *state, u32 *bits);
extern u32 audio_new(u32 kind, u32 slot, u32, u32);
extern void audio_play(u32 source, u32, u32, u32), audio_data(u32 source, const void *), audio_bytes(u32 source, u32);
extern void audio_rate(u32 source, u32), audio_channels(u32 source, u32), audio_bits(u32 source, u32);
extern u32 file_open(u32 area, const char *name, void *request), file_store(u32 area, const char *name, void *request);

#define RGB(r, g, b) (u32)(((r) >> 3) << 11 | ((g) >> 2) << 5 | (b) >> 3)
#define WHITE RGB(255, 255, 255)
extern void copy_screen(void *to, const void *from), show_screen(void *to, const void *from);
static u16 back[W * H] __attribute__((aligned(4))), page[W * H] __attribute__((aligned(4))); /* the picture being made; the level without what moves */
static u32 seed = 77;
static u32 rnd(void) { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; return seed; }

#ifndef HOST
int __aeabi_idiv(int a, int b) { /* this ARM has no divide */
    u32 n = a < 0 ? 0u - (u32)a : (u32)a, d = b < 0 ? 0u - (u32)b : (u32)b, q = 0;
    int k = 0;
    if (!d) return 0;
    while (k < 31 && d << k <= n >> 1 && !(d << k >> 31)) k++;
    for (; k >= 0; k--) if (d << k <= n) { n -= d << k; q |= 1u << k; }
    return (a < 0) != (b < 0) ? -(int)q : (int)q;
}
#endif

/* ---- drawing ---- */
static u32 mix(u32 a, u32 b, u32 t) { /* t: 0 is a, 32 is b */
    a = (a | a << 16) & 0x07e0f81f; b = (b | b << 16) & 0x07e0f81f;
    a = (a + ((b - a) * t >> 5)) & 0x07e0f81f;
    return (a | a >> 16) & 0xffff;
}
static void rect(u16 *to, int x, int y, int w, int h, u32 c, u32 t) {
    if (x < 0) { w += x; x = 0; }
    if (y < 0) { h += y; y = 0; }
    if (x + w > W) w = W - x;
    if (y + h > H) h = H - y;
    for (int j = 0; j < h; j++) {
        u16 *p = to + (y + j) * W + x;
        for (int i = 0; i < w; i++) p[i] = (u16)(t >= 32 ? c : mix(p[i], c, t));
    }
}
/* A bar with round ends, lit from above. */
static void pill(int x, int y, int w, int h, u32 c) {
    for (int j = 0; j < h; j++) {
        int e = j < h - 1 - j ? j : h - 1 - j, in = e == 0 ? 3 : e == 1 ? 1 : 0;
        u32 k = j < h / 2 ? mix(c, WHITE, (u32)(12 - j * 3 > 0 ? 12 - j * 3 : 0)) : mix(c, 0, (u32)(j - h / 2) * 3);
        rect(back, x + in, y + j, w - 2 * in, 1, k, 32);
    }
}
static void disc(int cx, int cy, u32 c, u32 t) { /* the ball: radius 3.5 */
    static const u8 HALF[8] = {2, 3, 4, 4, 4, 4, 3, 2};
    for (int j = 0; j < 8; j++) rect(back, cx - HALF[j], cy - 4 + j, HALF[j] * 2, 1, c, t);
}
static int text(int x, int y, int big, const char *s, u32 c, int show) {
    const Glyph *g = big ? big_glyphs : small_glyphs;
    const u8 *ink = big ? big_ink : small_ink;
    for (; *s; s++) {
        const Glyph *k = g + (*s - 32);
        const u8 *d = ink + k->at;
        if (show) for (int j = 0; j < k->h; j++, d += (k->w + 1) >> 1) {
            int yy = y + k->y + j;
            if (yy >= 0 && yy < H) for (int i = 0; i < k->w; i++) {
                u32 a = (d[i >> 1] >> ((i & 1) * 4)) & 15;
                int xx = x + k->x + i;
                if (a && xx >= 0 && xx < W) { u16 *p = back + yy * W + xx; *p = (u16)mix(*p, c, a * 2 + (a >> 3) + (a == 15)); }
            }
        }
        x += k->step;
    }
    return x;
}
static void centre(int y, int big, const char *s, u32 c) {
    int x = (W - text(0, 0, big, s, 0, 0)) / 2;
    text(x + 1, y + 1 + big, big, s, 0, 1);
    text(x, y, big, s, c, 1);
}
static char line[40];
static const char *with(const char *before, u32 n, const char *after) {
    char num[12]; int k = 0, at = 0;
    do { num[k++] = (char)('0' + n % 10); n /= 10; } while (n);
    while (*before) line[at++] = *before++;
    while (k) line[at++] = num[--k];
    while (*after) line[at++] = *after++;
    line[at] = 0;
    return line;
}

/* ---- sounds ---- */
enum { RATE = 22050, LONG = 5200, NOTES = 7, BAT = NOTES, WALL, METAL, GIFT, LOST, WON, SOUNDS };
static short wave_of[SOUNDS][LONG];
static u32 source[SOUNDS];
/* Two or three tones one after the other, each a soft square that dies away. */
static void make(int n, u32 a, u32 b, u32 c, int length, int loud) {
    u32 step[3] = {a, b, c}, at = 0;
    int part = c ? length / 3 : b ? length / 2 : length, k = 0, left = part;
    for (int i = 0; i < length; i++) {
        if (!left && k < 2) { k++; left = part; }
        if (left) left--;
        at += step[k] * 761; /* 2^24 / RATE: a whole wave is 2^24 */
        int saw = (int)((at >> 14) & 1023) - 512, tri = (saw < 0 ? -saw : saw) * 2 - 512; /* -512..512 */
        int v = tri * 3; if (v > 900) v = 900; if (v < -900) v = -900;
        int fade = (length - i) * 256 / LONG; if (c || b) fade = (left + part / 4) * 256 / (part + part / 4);
        wave_of[n][i] = (short)(v * fade / 256 * loud / 100 * 9);
    }
    source[n] = audio_new(1, (u32)n, 0, 0);
    audio_data(source[n], wave_of[n]); audio_bytes(source[n], (u32)length * 2); audio_rate(source[n], RATE);
    audio_channels(source[n], 1); audio_bits(source[n], 16);
}
static void sounds(void) {
    static const u16 SCALE[NOTES] = {523, 587, 659, 784, 880, 1047, 1175};
    for (int i = 0; i < NOTES; i++) make(i, SCALE[i], 0, 0, 3000, 70);
    make(BAT, 262, 0, 0, 1900, 85);
    make(WALL, 196, 0, 0, 1100, 50);
    make(METAL, 1568, 1397, 0, 1800, 45);
    make(GIFT, 659, 880, 1319, LONG, 60);
    make(LOST, 330, 247, 165, LONG, 90);
    make(WON, 784, 988, 1568, LONG, 70);
}
static void play(int n) { audio_play(source[n], 0, 0, 0); }

/* ---- the levels: 1-6 colours, S takes two hits, X never breaks ---- */
static const char *const MAP[LEVELS][ROWS] = {
    {"............", "111111111111", "222222222222", "333333333333", "444444444444"},
    {".....11.....", "....2222....", "...333333...", "..44444444..", ".5555555555.", "666666666666"},
    {"1.2.3.4.5.6.", ".1.2.3.4.5.6", "1.2.3.4.5.6.", ".1.2.3.4.5.6", "1.2.3.4.5.6.", "SS..SSSS..SS"},
    {"555......555", "5S5......5S5", "555..33..555", ".....33.....", "222..33..222", "2S2......2S2", "222......222"},
    {"SSSSSSSSSSSS", "S1111111111S", "S1222222221S", "S1233333321S", "S1222222221S", "S1111111111S"},
    {"6..........6", "66........66", "565......565", "5455....5545", "434444444434", ".3333333333.", "..22XXXX22.."},
    {".11..22..33.", ".11..22..33.", "XX..XX..XX..", ".44..55..66.", ".44..55..66.", "..XX..XX..XX", ".11..22..33."},
    {"...666666...", "..6S6666S6..", ".6666666666.", ".6S666666S6.", ".66SSSSSS66.", "..66666666..", "...666666..."},
    {"1X2X3X4X5X6X", "1.2.3.4.5.6.", "1.2.3.4.5.6.", "1.2.3.4.5.6.", "S.S.S.S.S.S."},
    {"SS33333333SS", "S3........3S", "3..444444..3", "3..4S55S4..3", "3..444444..3", "S3........3S", "SS33333333SS"},
    {"X1111..1111X", "X2222..2222X", "X3333..3333X", "XSSSS..SSSSX", "X4444..4444X", "X5555..5555X", "XXX......XXX"},
    {"S1S2S3S4S5S6", "1S2S3S4S5S6S", "S1S2S3S4S5S6", "XX.XX..XX.XX", "6S5S4S3S2S1S", "S6S5S4S3S2S1", "6S5S4S3S2S1S"}};
static const u16 COLOUR[9] = {0, RGB(236, 84, 82), RGB(244, 150, 60), RGB(246, 208, 76), RGB(92, 200, 124), RGB(76, 156, 240), RGB(176, 112, 232), RGB(188, 200, 214), RGB(92, 100, 116)};
static const u16 SKY[4][2] = {{RGB(20, 28, 58), RGB(52, 36, 84)}, {RGB(12, 44, 56), RGB(24, 72, 80)}, {RGB(50, 22, 46), RGB(92, 46, 56)}, {RGB(20, 40, 32), RGB(44, 70, 48)}};
enum { STEEL = 7, SOLID = 8 };
static u8 cell[ROWS][COLS], hits[ROWS][COLS];

static struct { int x, y, dx, dy, on, stuck; } ball[BALLS]; /* 1/256 pixels; dx, dy: a unit direction */
static struct { int x, y, dx, dy, left; u32 c; } bit[BITS];
static struct { int x, y, kind, on; } drop[DROPS];
enum { TITLE, READY, PLAY, CLEAR, OVER, PAUSED };
static int mode, resume, bat, bat_to, wide, sticky, slow, left, lives, combo, level, clock_, quiet, dull, choice, next_bit;
static u32 score, frame, was_down, wheel_at, wheel_known, started;
enum { SPAN = 46, SPAN_WIDE = 70 };
static int span(void) { return wide ? SPAN_WIDE : SPAN; }
static int inside(int x) { /* where the whole bat fits */
    int edge = (span() / 2 + 2) << 8;
    return x < edge ? edge : x > (W << 8) - edge ? (W << 8) - edge : x;
}

/* ---- the saved file ---- */
static struct { u32 magic, best, score, level, lives, sum; } kept;
static u32 request[16];
static u32 sum(void) { return kept.magic ^ kept.best * 3 ^ kept.score * 5 ^ kept.level * 7 ^ kept.lives * 11 ^ 0x5a17; }
static void ask(u32 op) {
    for (int i = 0; i < 16; i++) request[i] = 0;
    request[1] = op; request[5] = (u32)(unsigned long)&kept; request[6] = sizeof kept;
}
static void load(void) {
    kept.magic = 0; ask(3); file_open(1, "rally.sav", request);
    if (kept.magic != 0x4b434952 || kept.sum != sum() || kept.level >= 1000 || kept.lives > 9) { kept.best = kept.score = kept.level = kept.lives = 0; kept.magic = 0x4b434952; }
    choice = kept.lives ? 0 : 1;
}
/* Lives 0: no game to go on with. */
static void save(int going) {
    if (score > kept.best) kept.best = score;
    kept.score = going ? score : 0; kept.level = going ? (u32)level : 0; kept.lives = going ? (u32)lives : 0;
    kept.sum = sum(); ask(7); file_store(1, "rally.sav", request);
}

/* ---- the page behind ---- */
static u32 sky(int x, int y) {
    const u16 *s = SKY[(level >> 1) & 3];
    u32 t = (u32)(y * 137 >> 6) + (((x ^ y) & 1) * 8) + ((y & 1) * 4); /* 0..512, dithered */
    return mix(s[0], s[1], t >> 4);
}
static void draw_cell(int r, int c) {
    int x = LEFT + c * CELL_W, y = HIGH + r * CELL_H, k = cell[r][c];
    for (int j = 0; j < CELL_H; j++) for (int i = 0; i < CELL_W; i++) page[(y + j) * W + x + i] = (u16)sky(x + i, y + j);
    if (!k) return;
    u32 a = COLOUR[k], up = mix(a, WHITE, 16), down = mix(a, 0, 12);
    rect(page, x + 2, y + 3, CELL_W - 2, CELL_H - 3, 0, 12); /* its shadow stays in the cell */
    for (int j = 1; j < CELL_H - 1; j++) rect(page, x + 1, y + j, CELL_W - 2, 1, mix(up, a, (u32)j * 4 > 32 ? 32 : (u32)j * 4), 32);
    rect(page, x + 1, y + 1, CELL_W - 2, 1, up, 32);
    rect(page, x + 1, y + CELL_H - 2, CELL_W - 2, 1, down, 32);
    rect(page, x + CELL_W - 2, y + 2, 1, CELL_H - 3, down, 32);
    if (k == SOLID) for (int i = 0; i < 4; i++) rect(page, x + 4 + i * 5, y + 4, 2, 5, down, 32);
    if (k == STEEL && hits[r][c] == 1) for (int i = 0; i < 7; i++) rect(page, x + 8 + i, y + 3 + (i & 1) + i / 2, 2, 1, 0, 20); /* cracked */
}
static void draw_page(void) {
    for (int y = 0; y < H; y++) for (int x = 0; x < W; x++) page[y * W + x] = (u16)(y < TOP ? RGB(12, 14, 24) : sky(x, y));
    rect(page, 0, TOP - 1, W, 1, WHITE, 6);
    for (int r = 0; r < ROWS; r++) for (int c = 0; c < COLS; c++) if (cell[r][c]) draw_cell(r, c);
}

/* ---- play ---- */
/* Directions off the bat, far left to far right: sine and cosine of -64..64 degrees. */
static const short AIM[17][2] = {{-230, 112}, {-212, 143}, {-191, 171}, {-165, 196}, {-136, 217}, {-104, 234}, {-71, 246}, {-36, 253}, {0, 256},
    {36, 253}, {71, 246}, {104, 234}, {136, 217}, {165, 196}, {191, 171}, {212, 143}, {230, 112}};
static void aim(int i, int k) { ball[i].dx = AIM[k][0]; ball[i].dy = -AIM[k][1]; }
static void serve(void) {
    for (int i = 0; i < BALLS; i++) ball[i].on = 0;
    for (int i = 0; i < DROPS; i++) drop[i].on = 0;
    ball[0].on = 1; ball[0].stuck = 0x100; /* 0x100 + where on the bat */
    wide = sticky = slow = combo = quiet = 0;
    mode = READY;
}
static void start_level(void) {
    int n = level; while (n >= LEVELS) n -= LEVELS;
    left = dull = 0;
    for (int r = 0; r < ROWS; r++) for (int c = 0; c < COLS; c++) {
        int k = MAP[n][r] ? MAP[n][r][c] : '.';
        cell[r][c] = (u8)(k == '.' ? 0 : k == 'S' ? STEEL : k == 'X' ? SOLID : k - '0');
        hits[r][c] = k == 'S' ? 2 : 1;
        if (k != '.' && k != 'X') left++;
    }
    draw_page();
    serve();
}
static void new_game(int go_on) {
    seed ^= frame * 2654435761u; if (!seed) seed = 1;
    level = go_on ? (int)kept.level : 0; lives = go_on ? (int)kept.lives : 3; score = go_on ? kept.score : 0;
    bat = bat_to = (W / 2) << 8;
    start_level();
}
static void burst(int x, int y, u32 c, int n) {
    while (n--) {
        next_bit = (next_bit + 1) & (BITS - 1);
        u32 k = rnd();
        bit[next_bit].x = x << 8; bit[next_bit].y = y << 8; bit[next_bit].dx = (int)(k & 1023) - 512; bit[next_bit].dy = (int)(k >> 10 & 1023) - 700;
        bit[next_bit].left = 12 + (int)(k >> 20 & 15); bit[next_bit].c = c;
    }
}
static void gift(int x, int y) {
    for (int i = 0; i < DROPS; i++) if (!drop[i].on) {
        static const u8 KIND[16] = {0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 0};
        drop[i].on = 1; drop[i].x = x; drop[i].y = y << 8; drop[i].kind = KIND[rnd() >> 7 & 15];
        return;
    }
}
static void strike(int r, int c) {
    int x = LEFT + c * CELL_W + CELL_W / 2, y = HIGH + r * CELL_H + CELL_H / 2, k = cell[r][c];
    if (k == SOLID) { play(METAL); return; }
    quiet = 0;
    if (--hits[r][c]) { draw_cell(r, c); play(METAL); burst(x, y, COLOUR[k], 3); score += 5; return; }
    cell[r][c] = 0; left--;
    draw_cell(r, c);
    burst(x, y, COLOUR[k], 9);
    score += 10 * (u32)(1 + (combo >> 2 > 4 ? 4 : combo >> 2));
    play(combo < NOTES ? combo : NOTES - 1);
    combo++;
    if ((rnd() >> 9 & 7) == 0) gift(x, y);
}
static void yield(void) { /* one solid brick breaks, wherever */
    int n = (int)(rnd() >> 8 & 127);
    for (int turn = 0; turn < 2; turn++) for (int r = 0; r < ROWS; r++) for (int c = 0; c < COLS; c++) if (cell[r][c] == SOLID && (turn || n-- <= 0)) {
        cell[r][c] = 0; draw_cell(r, c); play(METAL);
        burst(LEFT + c * CELL_W + CELL_W / 2, HIGH + r * CELL_H + CELL_H / 2, COLOUR[SOLID], 9);
        return;
    }
}
static int brick_at(int x, int y) { /* pixels; strikes what is there */
    x -= LEFT; y -= HIGH;
    if (x < 0 || y < 0 || x >= COLS * CELL_W || y >= ROWS * CELL_H) return 0;
    int c = x / CELL_W, r = y / CELL_H;
    if (!cell[r][c]) return 0;
    strike(r, c);
    return 1;
}
static int speed(void) { /* 1/256 pixels a frame */
    int v = 1150 + (level > 14 ? 14 : level) * 45 + (combo > 20 ? 20 : combo) * 7;
    return slow ? v * 5 / 8 : v;
}
static void move_ball(int i) {
    if (ball[i].stuck) {
        int x = bat + (ball[i].stuck - 0x100) * 256;
        ball[i].x = x < (R + 1) << 8 ? (R + 1) << 8 : x > (W - R - 1) << 8 ? (W - R - 1) << 8 : x; ball[i].y = (BAT_Y - R - 1) << 8;
        return;
    }
    int v = speed() / 4;
    for (int n = 0; n < 4; n++) {
        int x = ball[i].x + ball[i].dx * v / 256, px = x >> 8, py = ball[i].y >> 8, side = ball[i].dx < 0 ? -R : R;
        if (px < R + 1 || px > W - R - 1) { ball[i].dx = px < R + 1 ? (ball[i].dx < 0 ? -ball[i].dx : ball[i].dx) : (ball[i].dx > 0 ? -ball[i].dx : ball[i].dx); play(WALL); }
        else if (brick_at(px + side, py - R + 1) || brick_at(px + side, py + R - 1)) ball[i].dx = -ball[i].dx;
        else ball[i].x = x;
        int y = ball[i].y + ball[i].dy * v / 256;
        px = ball[i].x >> 8; py = y >> 8; side = ball[i].dy < 0 ? -R : R;
        if (py < TOP + R) { if (ball[i].dy < 0) ball[i].dy = -ball[i].dy; play(WALL); }
        else if (brick_at(px - R + 1, py + side) || brick_at(px + R - 1, py + side)) ball[i].dy = -ball[i].dy;
        else ball[i].y = y;
        int off = px - (bat >> 8), half = span() / 2 + R;
        if (ball[i].dy > 0 && py + R >= BAT_Y && py < BAT_Y + BAT_H && off >= -half && off <= half) {
            int k = 8 + off * 8 / half;
            if (k == 8) k = ball[i].dx < 0 ? 7 : 9; /* never straight up */
            aim(i, k);
            ball[i].y = (BAT_Y - R - 1) << 8;
            combo = 0; play(BAT);
            if (sticky) { ball[i].stuck = 0x100 + off; quiet = 0; }
            return;
        }
    }
    if ((ball[i].y >> 8) > H + 8) ball[i].on = 0;
}
static void take(int kind) {
    play(GIFT);
    if (kind == 0) { wide = 900; bat = inside(bat); }
    if (kind == 1) for (int i = 0; i < BALLS; i++) if (!ball[i].on) { /* one more ball, from one in play */
        for (int j = 0; j < BALLS; j++) if (ball[j].on && !ball[j].stuck && j != i) { ball[i] = ball[j]; ball[i].dx = -ball[i].dx; break; }
        if (ball[i].on) ball[i].dy = -(ball[i].dy < 0 ? -ball[i].dy : ball[i].dy);
        else break;
    }
    if (kind == 2) slow = 450;
    if (kind == 3) sticky = 600;
    if (kind == 4 && lives < 9) lives++;
}
static void step(u32 pressed) {
    /* a caught ball goes by itself after five seconds */
    if ((pressed & 16) || (mode == PLAY && quiet > 150)) for (int i = 0; i < BALLS; i++) if (ball[i].on && ball[i].stuck) {
        int half = span() / 2 + R, off = (ball[i].x - bat) >> 8, k = 8 + (off < -half ? -half : off > half ? half : off) * 8 / half;
        ball[i].stuck = 0; aim(i, k == 8 ? 9 : k); mode = PLAY; play(BAT);
        break;
    }
    if (wide) wide--;
    if (sticky) sticky--;
    if (slow) slow--;
    int alive = 0;
    for (int i = 0; i < BALLS; i++) if (ball[i].on) { move_ball(i); alive += ball[i].on; }
    for (int i = 0; i < DROPS; i++) if (drop[i].on) {
        drop[i].y += 420;
        int y = drop[i].y >> 8, off = drop[i].x - (bat >> 8), half = span() / 2 + 10;
        if (y > BAT_Y - 6 && y < BAT_Y + BAT_H + 4 && off > -half && off < half) { drop[i].on = 0; take(drop[i].kind); score += 25; }
        else if (y > H + 8) drop[i].on = 0;
    }
    /* A ball that only meets walls and solid bricks is sent another way; every other time a solid brick gives way too. */
    if (mode == PLAY && ++quiet > 420) { quiet = 180; if (++dull & 1) yield(); for (int i = 0; i < BALLS; i++) if (ball[i].on && !ball[i].stuck) { int up = ball[i].dy < 0; aim(i, 2 + (int)(rnd() >> 8 & 3) + (ball[i].dx > 0 ? 9 : 0)); if (!up) ball[i].dy = -ball[i].dy; } }
    if (!left) { mode = CLEAR; clock_ = 60; score += 100; play(WON); return; }
    if (!alive) {
        play(LOST);
        if (--lives) serve(); else { mode = OVER; clock_ = 0; save(0); }
    }
}

/* ---- the picture ---- */
static void draw_play(void) {
    static const char *const LETTER[5] = {"W", "+", "S", "C", "1"};
    static const u16 TINT[5] = {RGB(76, 156, 240), RGB(246, 170, 60), RGB(92, 200, 124), RGB(176, 112, 232), RGB(236, 84, 110)};
    text(8, 15, 0, with("", score, ""), WHITE, 1);
    with("Level ", (u32)level + 1, "");
    text((W - text(0, 0, 0, line, 0, 0)) / 2, 15, 0, line, RGB(170, 180, 200), 1);
    for (int i = 0; i < lives - 1; i++) disc(W - 12 - i * 11, 11, RGB(236, 236, 244), 32);
    for (int i = 0; i < BITS; i++) if (bit[i].left) {
        bit[i].left--; bit[i].dy += 60; bit[i].x += bit[i].dx; bit[i].y += bit[i].dy;
        rect(back, bit[i].x >> 8, bit[i].y >> 8, 2, 2, bit[i].c, (u32)(bit[i].left > 7 ? 32 : bit[i].left * 4));
    }
    for (int i = 0; i < DROPS; i++) if (drop[i].on) {
        int y = drop[i].y >> 8, k = drop[i].kind;
        pill(drop[i].x - 11, y - 6, 22, 13, TINT[k]);
        text(drop[i].x - text(0, 0, 0, LETTER[k], 0, 0) / 2, y + 5, 0, LETTER[k], WHITE, 1);
    }
    int w = span(), x = (bat >> 8) - w / 2;
    rect(back, x + 2, BAT_Y + 3, w, BAT_H, 0, 10);
    pill(x, BAT_Y, w, BAT_H, sticky ? TINT[3] : RGB(226, 230, 240));
    if (!(wide && wide < 90 && (wide & 8))) { /* they blink before it shrinks */
        pill(x, BAT_Y, 9, BAT_H, TINT[4]); pill(x + w - 9, BAT_Y, 9, BAT_H, TINT[4]); }
    for (int i = 0; i < BALLS; i++) if (ball[i].on) {
        int bx = ball[i].x >> 8, by = ball[i].y >> 8;
        if (!ball[i].stuck) for (int n = 3; n; n--) disc(bx - ball[i].dx * n * 4 / 256, by - ball[i].dy * n * 4 / 256, slow ? TINT[2] : RGB(255, 210, 130), (u32)(14 - n * 4));
        disc(bx, by, WHITE, 32);
    }
}
static void draw(void) {
    copy_screen(back, page);
    if (mode != TITLE) draw_play();
    if (mode == TITLE) {
        centre(142, 1, "BRICK RALLY", WHITE);
        if (kept.lives) { with("Continue level ", kept.level + 1, ""); }
        for (int i = kept.lives ? 0 : 1; i < 2; i++) {
            int y = 156 + i * 22;
            if (i == choice) pill(80, y, 160, 19, RGB(47, 111, 222));
            centre(y + 14, 0, i ? "New game" : line, i == choice ? WHITE : RGB(170, 180, 200));
        }
        if (kept.best) centre(222, 0, with("Best ", kept.best, ""), RGB(246, 208, 76));
    } else if (mode == READY) centre(178, 0, "Turn the wheel to aim, Centre to serve", RGB(220, 226, 240));
    else if (mode == CLEAR) { centre(170, 1, "LEVEL CLEAR", WHITE); }
    else if (mode == PAUSED) { rect(back, 0, TOP, W, H - TOP, 0, 18); centre(130, 1, "PAUSED", WHITE); centre(152, 0, "Centre to go on", RGB(200, 208, 224)); }
    else if (mode == OVER) {
        rect(back, 0, TOP, W, H - TOP, 0, 18);
        centre(110, 1, "GAME OVER", WHITE);
        centre(138, 0, with("Score ", score, ""), WHITE);
        centre(158, 0, score && score == kept.best ? "A new best!" : with("Best ", kept.best, ""), RGB(246, 208, 76));
    }
    show_screen((void *)FB, back);
}
static void title(void) {
    static const char SHOW[5][COLS + 1] = {"111111111111", "222222222222", "333333333333", "444444444444", "555555555555"};
    level = 0;
    for (int r = 0; r < ROWS; r++) for (int c = 0; c < COLS; c++) { cell[r][c] = (u8)(r < 5 && !(((c * 5 + r * 3) & 7) == 1) ? SHOW[r][c] - '0' : 0); hits[r][c] = 1; }
    draw_page();
    mode = TITLE; choice = kept.lives ? 0 : 1;
}

int eapp_entry(void) { return 0; }
int eapp_frame(void *app, volatile u8 *reason) {
    (void)app;
    if (!started) { started = 1; load(); sounds(); title(); }
    if (reason && *reason == 5) { /* being closed */
        if (mode == PAUSED) mode = resume;
        if (mode == CLEAR) { level++; mode = READY; }
        if (mode == READY || mode == PLAY) save(1);
        *reason = 6;
        return 0;
    }
    u32 state = 0, bits = 0, down = input_poll(&state, &bits), turn = 0;
    if (down >> 30) down = 0;
    if (bits & (1u << 30)) {
        u32 pos = bits & 255;
        if (wheel_known) turn = ((wheel_at - pos + 128) & 255) - 128; /* clockwise is positive */
        wheel_at = pos; wheel_known = 1;
    } else wheel_known = 0;
    u32 pressed = down & ~was_down;
    was_down = down;
    frame++;
    if (mode == TITLE) {
        static int steps; steps += (int)turn;
        if (kept.lives && (steps > 20 || (pressed & 8))) { choice = 1; steps = 0; }
        if (kept.lives && (steps < -20 || (pressed & 4))) { choice = 0; steps = 0; }
        if (pressed & 16) { new_game(!choice); play(GIFT); }
    } else if (mode == PAUSED) {
        if (pressed & (16 | 32 | 2)) mode = resume;
    } else if (mode == OVER) {
        if (++clock_ > 20 && (pressed & (16 | 32))) title();
    } else {
        if (pressed & (32 | 2)) { resume = mode; mode = PAUSED; }
        else {
            bat_to += (int)turn * 460 + ((down & 8) ? 1700 : 0) - ((down & 4) ? 1700 : 0);
            bat_to = inside(bat_to);
            bat = inside(bat + (bat_to - bat) * 5 / 8);
            if (mode == CLEAR) { if (--clock_ == 0) { level++; start_level(); save(1); } }
            else step(pressed);
        }
    }
    draw();
    return 0;
}
