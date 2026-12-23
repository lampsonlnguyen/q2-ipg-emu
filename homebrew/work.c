/* An original self-test in the iPod's eapp format: sorting, recursion, maths,
 * jump tables, function pointers, byte and halfword work, long multiplies and
 * code that rewrites itself. Its results end up on the display, so two ways
 * of running it can be compared picture for picture. */
typedef unsigned int u32;
typedef unsigned short u16;
typedef unsigned char u8;
#define FB ((volatile u32 *)0x14020000)
enum { W = 320, H = 240 };
static u16 back[W * H];
static u32 frame, seed = 1;
static int nums[256];
static u8 bytes[1024];
static short halves[256];

static u32 rnd(void) { seed = seed * 1664525u + 1013904223u; return seed >> 8; }
static int fib(int n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
static void sort(int *a, int lo, int hi) {
    int i = lo, j = hi, p = a[(lo + hi) / 2];
    while (i <= j) {
        while (a[i] < p) i++;
        while (a[j] > p) j--;
        if (i <= j) { int t = a[i]; a[i++] = a[j]; a[j--] = t; }
    }
    if (lo < j) sort(a, lo, j);
    if (i < hi) sort(a, i, hi);
}
static u32 divide(u32 n, u32 d) { u32 q = 0, r = 0; for (int i = 31; i >= 0; i--) { r = r << 1 | (n >> i & 1); if (r >= d) { r -= d; q |= 1u << i; } } return q; }
static int op_add(int a, int b) { return a + b; }
static int op_mix(int a, int b) { return (int)(((long long)a * b) >> 16); }
static int op_shift(int a, int b) { return (a >> (b & 40)) ^ (int)((u32)a << (b & 31)); }
static int op_pick(int a, int b) {
    switch (b & 7) { case 0: return a; case 1: return -a; case 2: return a ^ b; case 3: return a & b; case 4: return a | b; case 5: return a * 7; case 6: return a > b ? a : b; default: return ~a; }
}
static int (*const OPS[4])(int, int) = {op_add, op_mix, op_shift, op_pick};
static u32 patch[4];

int eapp_entry(void) { return 0; }
static void put(int x, int y, u32 v) { if ((u32)x < W && (u32)y < H) back[y * W + x] = (u16)v; }

int eapp_frame(void) {
    for (int i = 0; i < 256; i++) { nums[i] = (int)(rnd() << 8) >> 8; halves[i] = (short)rnd(); }
    sort(nums, 0, 255);
    for (int i = 0; i < 1024; i++) bytes[i] = (u8)(bytes[i] + rnd());
    int acc = (int)frame;
    for (int i = 0; i < 256; i++) acc = OPS[i & 3](acc + halves[i], nums[i] >> 5) + bytes[i * 4 + (acc & 3)];
    /* mov r0, #n ; bx lr, with a new n each frame */
    patch[0] = 0xe3a00000u | (frame & 255);
    patch[1] = 0xe12fff1eu;
    acc += ((int (*)(void))patch)() * 1000;
    acc += fib(12) + (int)divide(0xfffffu + frame, 7 + (frame & 15));
    for (int y = 0; y < H; y++)
        for (int x = 0; x < W; x++) back[y * W + x] = (u16)(bytes[(x * 3 + y * 7 + frame) & 1023] * 0x101 ^ (acc >> (y >> 5)));
    for (int i = 0; i < 256; i++) for (int h = 0; h < 8; h++) put(32 + i, 120 + (nums[i] >> 17) + h, (u32)halves[i]);
    for (int i = 0; i < W * H / 2; i++) FB[i] = back[i * 2] | (u32)back[i * 2 + 1] << 16;
    frame++;
    return 0;
}
