/* Program entry for the Q2: Debian's crt1.o is not built for the Q2's
 * NaN-2008 ABI. The kernel leaves argc at 0($sp) with argv after it, the
 * loader leaves its finaliser in $v0, and __libc_start_main(main, argc, argv,
 * init, fini, rtld_fini, stack_end) does the rest. No init: main() reads its
 * own arguments. Same start code as q2-fish's sound worker. */
__asm__(".set noreorder\n"
        ".globl __start\n"
        "__start:\n"
        "  lui   $28, %hi(_gp)\n"
        "  addiu $28, $28, %lo(_gp)\n"
        "  move  $31, $0\n"
        "  lw    $5, 0($29)\n"
        "  addiu $6, $29, 4\n"
        "  li    $8, -8\n"
        "  and   $29, $29, $8\n"
        "  addiu $29, $29, -32\n"
        "  lui   $4, %hi(main)\n"
        "  addiu $4, $4, %lo(main)\n"
        "  move  $7, $0\n"
        "  sw    $0, 16($29)\n"
        "  sw    $2, 20($29)\n"
        "  sw    $29, 24($29)\n"
        "  lw    $25, %call16(__libc_start_main)($28)\n"
        "  jalr  $25\n"
        "  nop\n"
        "1: b 1b\n"
        "  nop\n"
        ".set reorder\n");
/* glibc reads this marker to pick its current stdio ABI */
const int _IO_stdin_used = 0x20001;

/* glibc 2.28 keeps these four in libc_nonshared.a, which a device doesn't
 * carry: each only adds the struct version (3 on o32) to the real call. */
struct stat64;
enum { STAT_VER = 3 };
int __xstat64(int ver, const char *path, struct stat64 *out);
int __lxstat64(int ver, const char *path, struct stat64 *out);
int __fxstat64(int ver, int fd, struct stat64 *out);
int __fxstatat64(int ver, int dir, const char *path, struct stat64 *out, int flags);
int stat64(const char *path, struct stat64 *out) { return __xstat64(STAT_VER, path, out); }
int lstat64(const char *path, struct stat64 *out) { return __lxstat64(STAT_VER, path, out); }
int fstat64(int fd, struct stat64 *out) { return __fxstat64(STAT_VER, fd, out); }
int fstatat64(int dir, const char *path, struct stat64 *out, int flags) { return __fxstatat64(STAT_VER, dir, path, out, flags); }
