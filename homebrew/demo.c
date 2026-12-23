/* A small original program in the iPod's eapp format, to test the emulator
 * without any game: it paints moving colour bands straight into the display
 * buffer and draws a dot that the click wheel moves round a ring. */
typedef unsigned int u32;
typedef unsigned short u16;
#define FB ((volatile u32 *)0x14020000)
enum { W = 320, H = 240 };
extern void input_poll(u32 *state, u32 *bits);
static u32 frame, spot = 40, last_pos, have_pos;
static u16 back[W * H];
static const signed char SINE[64] = {
    0, 12, 25, 37, 49, 60, 71, 81, 90, 98, 106, 112, 117, 122, 125, 126,
    127, 126, 125, 122, 117, 112, 106, 98, 90, 81, 71, 60, 49, 37, 25, 12,
    0, -12, -25, -37, -49, -60, -71, -81, -90, -98, -106, -112, -117, -122, -125, -126,
    -127, -126, -125, -122, -117, -112, -106, -98, -90, -81, -71, -60, -49, -37, -25, -12};

int eapp_entry(void) { return 0; }

int eapp_frame(void) {
    u32 state = 0, bits = 0;
    input_poll(&state, &bits);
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
    frame++;
    return 0;
}
