/* The parts of the app that are easier in C: the AAC decoder, the picture
 * decoder and the Q2's sound output (opened the way q2-fish's sound worker
 * and Q2 Pod's internals.md, "A game with the sound", lay out). */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/statvfs.h>
#include <unistd.h>
#include "neaacdec.h"

#define STB_IMAGE_IMPLEMENTATION
#define STBI_ONLY_JPEG
#define STBI_ONLY_PNG
#define STBI_NO_STDIO
#define STBI_NO_SIMD
#define STBI_MAX_DIMENSIONS 4096
#include "stb_image.h"

/* ---- pictures: RGB, freed with q2_free ---- */
unsigned char *q2_image(const unsigned char *data, int len, int *w, int *h) {
    int n;
    if (!stbi_info_from_memory(data, len, w, h, &n) || (long)*w * *h > 2048L * 2048) return 0;
    return stbi_load_from_memory(data, len, w, h, &n, 3);
}
void q2_free(void *p) { free(p); }

/* ---- the card ---- */
/* Free megabytes where `path` is; -1 when that can't be told. */
int q2_free_mb(const char *path) {
    struct statvfs v;
    if (statvfs(path, &v)) return -1;
    unsigned long long mb = (unsigned long long)v.f_bavail * v.f_frsize >> 20;
    return mb > 0x7fffffff ? 0x7fffffff : (int)mb;
}
/* Everything written to the card `path` is on reaches it. */
void q2_sync(const char *path) {
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd >= 0) { syncfs(fd); close(fd); }
}

/* ---- AAC, 16 bits ---- */
void *q2_aac_open(unsigned char *config, unsigned long len, unsigned *rate, unsigned *channels) {
    NeAACDecHandle h = NeAACDecOpen();
    unsigned long r = 0; unsigned char c = 0;
    if (!h) return 0;
    NeAACDecConfigurationPtr set = NeAACDecGetCurrentConfiguration(h);
    set->outputFormat = FAAD_FMT_16BIT;
    set->downMatrix = 1;
    NeAACDecSetConfiguration(h, set);
    if (NeAACDecInit2(h, config, len, &r, &c) < 0 || !r || !c) { NeAACDecClose(h); return 0; }
    *rate = (unsigned)r; *channels = c;
    return h;
}
/* Samples written to `out` (all channels), at most `room`; -1 on a bad frame. */
int q2_aac_decode(void *h, unsigned char *data, unsigned long len, short *out, unsigned room, unsigned *rate, unsigned *channels) {
    NeAACDecFrameInfo info;
    short *pcm = NeAACDecDecode(h, &info, data, len);
    if (info.error) return -1;
    if (!pcm || !info.samples) return 0;
    unsigned n = info.samples < room ? (unsigned)info.samples : room;
    memcpy(out, pcm, n * sizeof *out);
    *rate = (unsigned)info.samplerate; *channels = info.channels;
    return (int)n;
}
void q2_aac_close(void *h) { NeAACDecClose(h); }

/* ---- output: alsa-lib, found when it is needed ---- */
typedef struct snd_pcm snd_pcm_t;
static int (*pcm_open)(snd_pcm_t **, const char *, int, int);
static int (*pcm_set)(snd_pcm_t *, int, int, unsigned, unsigned, int, unsigned);
static long (*pcm_write)(snd_pcm_t *, const void *, unsigned long);
static int (*pcm_recover)(snd_pcm_t *, int, int);
static int (*pcm_drop)(snd_pcm_t *);
static int (*pcm_close)(snd_pcm_t *);
static snd_pcm_t *pcm;
static int on_jack;
#define DAC_PCM 0xc0044d1bu
#define DAC_MUTE 0xc0044d1fu
static void dac(unsigned long request, int value) {
    int fd = open("/dev/shanling_dac", O_RDWR | O_CLOEXEC);
    if (fd >= 0) { ioctl(fd, request, &value); close(fd); }
}
/* "usb": the card /proc/asound/cards lists as USB-Audio */
static const char *usb_card(char *out) {
    static char cards[2048];
    int fd = open("/proc/asound/cards", O_RDONLY | O_CLOEXEC);
    long n = fd >= 0 ? read(fd, cards, sizeof cards - 1) : 0;
    if (fd >= 0) close(fd);
    cards[n > 0 ? n : 0] = 0;
    char *p = strstr(cards, ": USB-Audio - ");
    if (!p) return "plughw:1,0";
    while (p > cards && p[-1] != '\n') p--;
    while (*p == ' ') p++;
    memcpy(out, "plughw:?,0", 11);
    out[7] = *p;
    return out;
}
int q2_sound_open(const char *dev, unsigned rate, unsigned frames, const volatile int *stop) {
    void *lib = dlopen("libasound.so.2", RTLD_NOW);
    if (!lib) return -1;
    *(void **)&pcm_open = dlsym(lib, "snd_pcm_open");
    *(void **)&pcm_set = dlsym(lib, "snd_pcm_set_params");
    *(void **)&pcm_write = dlsym(lib, "snd_pcm_writei");
    *(void **)&pcm_recover = dlsym(lib, "snd_pcm_recover");
    *(void **)&pcm_drop = dlsym(lib, "snd_pcm_drop");
    *(void **)&pcm_close = dlsym(lib, "snd_pcm_close");
    if (!pcm_open || !pcm_set || !pcm_write || !pcm_recover || !pcm_drop || !pcm_close) return -2;
    char usb[16];
    if (!strcmp(dev, "usb")) dev = usb_card(usb);
    on_jack = !strcmp(dev, "plughw:0,0");
    int err = -1;
    for (int i = 0; i < (on_jack ? 20 : 50) && !*stop; i++) { /* the player lets go a moment later */
        if (!(err = pcm_open(&pcm, dev, 0, 0))) break;
        pcm = 0;
        usleep(100000);
    }
    if (!pcm) return err ? err : -3;
    for (int i = 0; ; i++) {
        /* eight mixes of room, 93 ms: a slow frame must not break the sound */
        err = pcm_set(pcm, 2 /* S16_LE */, 3 /* interleaved */, 2, rate, 1, (unsigned)(8000000ull * frames / rate));
        if (err != -EBUSY || i >= (on_jack ? 19 : 49) || *stop) break;
        usleep(100000);
    }
    if (err) { pcm_close(pcm); pcm = 0; return err; }
    if (on_jack) { dac(DAC_PCM, 0); dac(DAC_MUTE, 0); }
    return 0;
}
/* Waits for room, which paces the mixer. */
int q2_sound_write(const short *data, unsigned frames) {
    for (int tries = 0; frames; ) {
        long n = pcm_write(pcm, data, frames);
        if (n < 0) { /* ran dry (or slept): start again and write the same piece */
            int err = pcm_recover(pcm, (int)n, 1);
            if (err < 0) return err;
            if (++tries > 3) return (int)n;
            continue;
        }
        data += n * 2; frames -= (unsigned)n;
    }
    return 0;
}
void q2_sound_close(void) {
    if (!pcm) return;
    pcm_drop(pcm); pcm_close(pcm); pcm = 0;
    if (on_jack) dac(DAC_MUTE, 1);
}
