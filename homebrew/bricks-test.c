/* Plays Brick Rally on a computer: a simple player follows the ball through
 * every level. Fails if a level can't be finished, or the picture, the bat or
 * the saved file go wrong. usage: bricks-test [PICTURES-DIR | GAME-NUMBER] */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static unsigned int host_fb[320 * 240 / 2];
#define FB host_fb
#define HOST
#include "bricks.c"
static u32 buttons, ring = 100, plays, saves;
static u8 disk[64]; static int on_disk;
static void *buffer; /* request words are 32 bits: remember the real address */
u32 input_poll(u32 *state, u32 *bits) { (void)state; *bits = 1u << 30 | (ring & 255); return buttons; }
u32 audio_new(u32 kind, u32 slot, u32 a, u32 b) { (void)kind; (void)a; (void)b; return slot + 1; }
void audio_play(u32 s, u32 a, u32 b, u32 c) { (void)a; (void)b; (void)c; if (!s || s > SOUNDS) abort(); plays++; }
void audio_data(u32 s, const void *p) { (void)s; (void)p; } void audio_bytes(u32 s, u32 n) { (void)s; (void)n; }
void audio_rate(u32 s, u32 n) { (void)s; (void)n; } void audio_channels(u32 s, u32 n) { (void)s; (void)n; } void audio_bits(u32 s, u32 n) { (void)s; (void)n; }
u32 file_open(u32 a, const char *n, void *r) { (void)a; (void)n; (void)r; buffer = &kept; if (on_disk) memcpy(buffer, disk, sizeof kept); return 1; }
u32 file_store(u32 a, const char *n, void *r) { (void)a; (void)n; if (((u32 *)r)[1] != 7 || ((u32 *)r)[6] != sizeof kept) abort(); memcpy(disk, &kept, sizeof kept); on_disk = 1; saves++; return 1; }
void copy_screen(void *to, const void *from) { memcpy(to, from, W * H * 2); }
void show_screen(void *to, const void *from) { for (int y = 0; y < H; y++) memcpy((u16 *)to + y * W, (const u16 *)from + (H - 1 - y) * W, W * 2); }
static void shot(const char *dir, const char *name) {
    char path[300]; snprintf(path, sizeof path, "%s/%s.ppm", dir, name);
    FILE *f = fopen(path, "wb"); if (!f) return;
    fprintf(f, "P6\n320 240\n255\n");
    for (int i = 0; i < W * H; i++) { u32 p = ((u16 *)host_fb)[(H - 1 - i / W) * W + i % W]; fputc((p >> 11) * 255 / 31, f); fputc((p >> 5 & 63) * 255 / 63, f); fputc((p & 31) * 255 / 31, f); }
    fclose(f);
}
static void tick(u32 b) { buttons = b; eapp_frame(0, 0); }
#define CHECK(x) do { if (!(x)) { printf("FAILED line %d: %s (level %d, frame %u)\n", __LINE__, #x, level + 1, frame); return 1; } } while (0)
int main(int argc, char **argv) {
    const char *dir = argc > 1 && !atoi(argv[1]) ? argv[1] : 0;
    if (argc > 1) seed += (u32)atoi(argv[1]) * 7919u;
    tick(0); tick(0); CHECK(mode == TITLE && !kept.lives);
    if (dir) shot(dir, "title");
    tick(16); CHECK(mode == READY && left == 48);
    if (dir) { tick(0); shot(dir, "ready"); }
    int seen = 0, count = 0, lost = 0; u32 began = frame;
    for (long n = 0; n < 4000000 && seen < 2 * LEVELS; n++) {
        int low = -1, target = 160;
        for (int i = 0; i < BALLS; i++) if (ball[i].on && (low < 0 || (ball[i].dy > 0 && ball[i].y > ball[low].y))) low = i;
        if (low >= 0) target = (ball[low].x >> 8) + (int)(frame / 40 % 5 - 2) * (span() / 7); /* off centre, to aim about */
        int off = target - (bat_to >> 8), by = off * 256 / 460; if (by > 34) by = 34; if (by < -34) by = -34;
        ring -= (u32)by;
        int at = level, before = lives;
        tick(mode == READY && (n & 1) ? 16 : 0);
        CHECK(bat >= (span() / 2) << 8 && bat <= (W - span() / 2) << 8);
        CHECK(left >= 0 && lives >= 0 && lives <= 9);
        for (int i = 0; i < BALLS; i++) if (ball[i].on) CHECK(ball[i].x >= 0 && ball[i].x < W << 8 && ball[i].y > (TOP - 2) << 8);
        if (lives < before) { lost++; if (lives < 3) lives = 3; }
        if (dir && frame - began == 260 && level < LEVELS) { char name[20]; snprintf(name, sizeof name, "level%02d", level + 1); shot(dir, name); }
        if (dir && mode == CLEAR && level == 0 && clock_ == 40) shot(dir, "clear");
        if (level != at) { printf("level %d: %u s\n", at + 1, (frame - began) / 30); began = frame; seen++; count = 0; CHECK(kept.level == (u32)level); }
        CHECK(++count < 60000);
    }
    CHECK(seen == 2 * LEVELS && plays > 100 && saves == (u32)seen);
    /* leave in the middle, come back, go on */
    u8 reason = 5; u32 had = score; int at = level, with_lives = lives;
    eapp_frame(0, &reason); CHECK(reason == 6 && kept.lives == (u32)with_lives);
    started = 0; mode = 0; score = 0; tick(0); CHECK(mode == TITLE && choice == 0);
    if (dir) shot(dir, "continue");
    tick(16); CHECK(level == at && score == had && lives == with_lives);
    tick(0); tick(32); CHECK(mode == PAUSED); if (dir) shot(dir, "paused"); tick(0); tick(16); CHECK(mode == READY);
    /* lose on purpose */
    for (int n = 0; n < 20000 && mode != OVER; n++) { ring += ball[0].x >> 8 > 160 ? 30u : (u32)-30; tick(mode == READY && (n & 1) ? 16 : 0); }
    CHECK(mode == OVER && !kept.lives && kept.best >= had);
    if (dir) shot(dir, "over");
    for (int n = 0; n < 30; n++) tick(0);
    tick(16); CHECK(mode == TITLE && choice == 1);
    /* a damaged file is ignored */
    disk[5] ^= 1; started = 0; tick(0); CHECK(!kept.best && !kept.lives);
    printf("ok: %d levels, %d balls lost, %u sounds, score %u\n", seen, lost, plays, had);
    return 0;
}
