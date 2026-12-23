/* A small original program in the iPod's eapp format, to test the emulator
 * without any game: it paints moving colour bands straight into the display
 * buffer and draws a dot that the click wheel moves round a ring. A note
 * (A, 441 Hz) sounds every two seconds, and one an octave up for Centre. Next starts a steady one (662 Hz) that
 * Prev stops. */
typedef unsigned int u32;
typedef unsigned short u16;
#define FB ((volatile u32 *)0x14020000)
enum { W = 320, H = 240 };
extern u32 input_poll(u32 *state, u32 *bits);
static u32 frame, spot = 40, last_pos, have_pos;
static u16 back[W * H];
static const signed char SINE[64] = {
    0, 12, 25, 37, 49, 60, 71, 81, 90, 98, 106, 112, 117, 122, 125, 126,
    127, 126, 125, 122, 117, 112, 106, 98, 90, 81, 71, 60, 49, 37, 25, 12,
    0, -12, -25, -37, -49, -60, -71, -81, -90, -98, -106, -112, -117, -122, -125, -126,
    -127, -126, -125, -122, -117, -112, -106, -98, -90, -81, -71, -60, -49, -37, -25, -12};

extern u32 audio_new(u32 kind, u32 slot, u32, u32);
extern void audio_stop(u32 source), audio_repeat(u32 source, u32 plays);
extern void audio_play(u32 source, u32, u32, u32), audio_data(u32 source, const void *), audio_bytes(u32 source, u32);
extern void audio_rate(u32 source, u32), audio_channels(u32 source, u32), audio_bits(u32 source, u32);
enum { RATE = 22050, NOTE = RATE / 2 };
static short low[NOTE], high[NOTE], steady[NOTE];
static u32 low_source, high_source, steady_source, was_down;
static u32 note(short *out, u32 slot, u32 step, int fade) { /* step: 64ths of a wave a sample, times 256 */
    for (u32 i = 0, at = 0; i < NOTE; i++, at += step) out[i] = (short)(SINE[(at >> 8) & 63] * (fade ? (int)(NOTE - i) : NOTE / 4) / 128);
    u32 s = audio_new(1, slot, 0, 0);
    audio_data(s, out); audio_bytes(s, sizeof low); audio_rate(s, RATE); audio_channels(s, 1); audio_bits(s, 16);
    return s;
}

int eapp_entry(void) { return 0; }

int eapp_frame(void) {
    u32 state = 0, bits = 0;
    u32 buttons = input_poll(&state, &bits);
    if (bits & (1u << 30)) {
        u32 pos = bits & 255;
        if (have_pos) spot = (spot - (((pos - last_pos + 128) & 255) - 128)) & 255;
        last_pos = pos; have_pos = 1;
    }
    for (int y = 0; y < H; y++)
        for (int x = 0; x < W; x++) {
            int v = SINE[(x / 5 + frame) & 63] + SINE[(y / 4 - frame) & 63];
            back[y * W + x] = (u16)((((v + 256) >> 5) << 11) | (((x + y) >> 5) << 5) | ((y >> 4) + 8));
        }
    int cx = W / 2 + SINE[(spot / 4 + 16) & 63] * 90 / 127, cy = H / 2 + SINE[(spot / 4) & 63] * 90 / 127;
    for (int y = -8; y <= 8; y++)
        for (int x = -8; x <= 8; x++)
            if (x * x + y * y <= 64) back[(cy + y) * W + cx + x] = 0xffff;
    for (int i = 0; i < W * H / 2; i++) FB[i] = back[i * 2] | (u32)back[i * 2 + 1] << 16;
    if (!low_source) { low_source = note(low, 0, 328, 1); high_source = note(high, 1, 655, 1); steady_source = note(steady, 2, 492, 0); audio_repeat(steady_source, 0); }
    if (frame % 60 == 0) audio_play(low_source, 0, 0, 0);
    u32 pressed = (buttons >> 30) ? 0 : buttons & ~was_down;
    was_down = (buttons >> 30) ? 0 : buttons;
    if (pressed & 16) audio_play(high_source, 0, 0, 0);
    if (pressed & 8) audio_play(steady_source, 0, 0, 0);
    if (pressed & 4) audio_stop(steady_source);
    frame++;
    return 0;
}
