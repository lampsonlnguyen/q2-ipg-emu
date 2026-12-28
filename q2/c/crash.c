/* A crash leaves its details in the log before the program ends: the signal,
 * the address, where the code was and what is loaded where. Only calls that
 * are safe in a signal handler. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <signal.h>
#include <stdint.h>
#include <string.h>
#include <ucontext.h>
#include <unistd.h>

static uintptr_t code_from, code_to; /* the recompiled code */
static char handler_stack[16384];

static void say(const char *s) { if (write(2, s, strlen(s)) < 0) {} }
static void hex(uintptr_t v) {
    char s[2 + 2 * sizeof v + 1], *p = s + sizeof s - 1;
    *p = 0;
    do { *--p = "0123456789abcdef"[v & 15]; v >>= 4; } while (v);
    *--p = 'x'; *--p = '0';
    say(p);
}
static void crashed(int sig, siginfo_t *info, void *context) {
    ucontext_t *u = context;
    uintptr_t pc = 0, ra = 0;
#if defined(__mips__)
    pc = (uintptr_t)u->uc_mcontext.pc; ra = (uintptr_t)u->uc_mcontext.gregs[31];
#elif defined(__x86_64__)
    pc = (uintptr_t)u->uc_mcontext.gregs[REG_RIP];
#endif
    say("\ncrashed: ");
    say(sig == SIGSEGV ? "bad address" : sig == SIGBUS ? "bus error (a file that can't be read, or an odd address)" : sig == SIGILL ? "bad instruction" : sig == SIGFPE ? "arithmetic" : "stopped by itself");
    if (sig != SIGABRT) { say(", touching "); hex((uintptr_t)info->si_addr); }
    say(", at "); hex(pc); say(", from "); hex(ra);
    if (pc >= code_from && pc < code_to) { say(", in recompiled code +"); hex(pc - code_from); }
    say("\n");
    char part[1024];
    int fd = open("/proc/self/maps", O_RDONLY | O_CLOEXEC);
    for (long n; fd >= 0 && (n = read(fd, part, sizeof part)) > 0; ) if (write(2, part, (size_t)n) < 0) break;
    fsync(2);
    /* SA_RESETHAND: the same thing happens again on return, and ends it */
    if (sig == SIGABRT) raise(sig);
}
void q2_catch_crashes(void) {
    stack_t stack = { .ss_sp = handler_stack, .ss_size = sizeof handler_stack };
    sigaltstack(&stack, 0);
    struct sigaction a;
    memset(&a, 0, sizeof a);
    a.sa_sigaction = crashed;
    a.sa_flags = SA_SIGINFO | SA_ONSTACK | SA_RESETHAND;
    int signals[] = { SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGABRT };
    for (unsigned i = 0; i < sizeof signals / sizeof *signals; i++) sigaction(signals[i], &a, 0);
}
void q2_code_at(uintptr_t from, uintptr_t to) { code_from = from; code_to = to; }
