/* Program for the ldb-unwind end-to-end oracle (tests/e2e.rs). gdb stops
 * at every call of bp_here, at the first instruction of `pressure`, and in
 * libc's `write`; at each stop it dumps the backtrace it computes. */
#include <signal.h>
#include <stdlib.h>
#include <string.h>
#include <sys/time.h>
#include <unistd.h>

volatile long sink;

__attribute__((noinline)) void bp_here(int id) {
    sink += id;
    __asm__ volatile("" ::: "memory");
}

/* Deep recursion, not a tail call. */
__attribute__((noinline)) int recurse(int n, int id) {
    if (n == 0) {
        bp_here(id);
        return 1;
    }
    int r = recurse(n - 1, id) + 1;
    sink += r;
    return r;
}

/* Many values live across a call: callee-saved registers get saved. */
__attribute__((noinline)) long pressure(long a, long b, long c, long d, long e, long f) {
    long x1 = a * 3 + sink, x2 = b * 5 + sink, x3 = c * 7 + sink;
    long x4 = d * 11 + sink, x5 = e * 13 + sink, x6 = f * 17 + sink;
    bp_here(2);
    return x1 * x2 + x3 * x4 + x5 * x6 + sink;
}

/* A variable-length array: the CFA must come from the frame pointer. */
__attribute__((noinline)) long vla(int n) {
    volatile char buf[n];
    memset((char *)buf, 1, n);
    bp_here(5);
    return buf[n / 2] + sink;
}

/* An over-aligned local: stack realignment (DRAP with gcc, expressions). */
__attribute__((noinline)) long aligned(long v) {
    volatile long big[8] __attribute__((aligned(64)));
    big[0] = v;
    bp_here(6);
    return big[0] + sink;
}

static int cmp_calls;
static int cmp(const void *a, const void *b) {
    if (cmp_calls++ == 0)
        bp_here(3); /* inside qsort, inside libc */
    return *(const int *)a - *(const int *)b;
}

static void handler(int sig) {
    (void)sig;
    recurse(3, 4); /* below it: the signal frame, then raise() in libc */
}

static volatile int ticked;
static void tick(int sig) {
    (void)sig;
    ticked = 1;
    bp_here(7); /* below it: the signal frame, then user code at any pc */
}

__attribute__((noinline)) void spin(void) {
    while (!ticked)
        sink++;
}

int main(void) {
    recurse(20, 1);
    pressure(1, 2, 3, 4, 5, 6);
    int arr[8] = {5, 3, 7, 1, 8, 2, 6, 4};
    qsort(arr, 8, sizeof(int), cmp);
    signal(SIGUSR1, handler);
    raise(SIGUSR1);
    vla(100 + (int)(sink & 1));
    aligned(9);
    signal(SIGALRM, tick);
    struct itimerval it = {{0, 0}, {0, 20000}};
    setitimer(ITIMER_REAL, &it, 0);
    spin();
    write(1, "", 0); /* gdb stops in libc's write */
    return (int)(sink & 0);
}
