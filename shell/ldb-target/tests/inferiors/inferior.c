// Test inferior for ldb-target. One binary, many modes: `inferior <mode> [args...]`.
// Built by the tests with: gcc -g -O0 -no-pie -fno-pie -pthread.
#define _GNU_SOURCE
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/time.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define NOINLINE __attribute__((noinline))

volatile long counter;
volatile long watched;
unsigned char rw_data[64] = "initial data";

NOINLINE long add_args(long a, long b, long c, long d, long e, long f) {
    counter++;
    return a + b + c + d + e + f;
}
NOINLINE void hit(long i) { counter += i; }
NOINLINE double fp_fn(double x) { return x * 2.0; }
NOINLINE long text_fn(void) { return 1111; }
NOINLINE void write_watched(long v) { watched = v; }
NOINLINE long leaf(long x) { return x * 3 + 1; }
NOINLINE long caller(long x) { return leaf(x) + leaf(x + 1); }
NOINLINE long recurse(long n) { return n <= 0 ? 0 : 1 + recurse(n - 1); }

#define F(n) NOINLINE void f##n(void) { counter += n; }
F(0) F(1) F(2) F(3) F(4) F(5) F(6) F(7) F(8) F(9) F(10) F(11)
F(12) F(13) F(14) F(15) F(16) F(17) F(18) F(19) F(20) F(21) F(22) F(23)

// ---- threads -------------------------------------------------------------------------

#define MAX_THREADS 64
static long per_thread[MAX_THREADS];
static int iterations;
static pthread_barrier_t barrier;

NOINLINE void thread_hit(long idx, long j) { per_thread[idx] += j + 1; }

static void *thread_main(void *arg) {
    long idx = (long)arg;
    pthread_barrier_wait(&barrier);
    for (int j = 0; j < iterations; j++) thread_hit(idx, j);
    return NULL;
}

static int mode_threads(int n, int m) {
    pthread_t th[MAX_THREADS];
    iterations = m;
    pthread_barrier_init(&barrier, NULL, n);
    for (long i = 0; i < n; i++) pthread_create(&th[i], NULL, thread_main, (void *)i);
    for (int i = 0; i < n; i++) pthread_join(th[i], NULL);
    long want = (long)m * (m + 1) / 2;
    for (int i = 0; i < n; i++)
        if (per_thread[i] != want) return 10 + i;
    return 0;
}

static volatile long storm_hits;
NOINLINE void storm_fn(long r) { __atomic_add_fetch(&storm_hits, 1, __ATOMIC_SEQ_CST); (void)r; }
static void *storm_main(void *arg) { storm_fn((long)arg); return NULL; }

static int mode_storm(int rounds, int n) {
    for (int r = 0; r < rounds; r++) {
        pthread_t th[MAX_THREADS];
        for (long i = 0; i < n; i++) pthread_create(&th[i], NULL, storm_main, (void *)(long)r);
        for (int i = 0; i < n; i++) pthread_join(th[i], NULL);
    }
    return storm_hits == (long)rounds * n ? 0 : 1;
}

static int block_pipe[2];
static void *blocked_main(void *arg) {
    (void)arg;
    char c = 0;
    ssize_t r;
    do r = read(block_pipe[0], &c, 1); while (r < 0);
    return (void *)(long)c;
}

static int mode_blocked(int n) {
    pthread_t th;
    if (pipe(block_pipe)) return 99;
    pthread_create(&th, NULL, blocked_main, NULL);
    usleep(20000); // let the thread block in read()
    for (int i = 0; i < n; i++) hit(i);
    if (write(block_pipe[1], "x", 1) != 1) return 98;
    void *ret;
    pthread_join(th, &ret);
    return (long)ret == 'x' ? 0 : 1;
}

static void *spin_main(void *arg) { (void)arg; for (;;) __asm__ volatile(""); return NULL; }

// ---- signals -------------------------------------------------------------------------

static volatile sig_atomic_t usr1_count, int_count;
static void on_usr1(int s) { (void)s; usr1_count++; }
static void on_int(int s) { (void)s; int_count++; }

static int mode_signals(void) {
    signal(SIGUSR1, on_usr1);
    signal(SIGINT, on_int);
    raise(SIGUSR1);
    raise(SIGINT);
    kill(getpid(), SIGUSR1);
    return usr1_count * 10 + int_count;
}

static void block_all(void) {
    sigset_t all;
    sigfillset(&all);
    sigprocmask(SIG_BLOCK, &all, NULL);
}

// ---- attach --------------------------------------------------------------------------

volatile long ticks;
NOINLINE void tick_fn(void) { __atomic_add_fetch(&ticks, 1, __ATOMIC_SEQ_CST); }
static void *ticker(void *arg) {
    (void)arg;
    for (;;) { tick_fn(); usleep(1000); }
    return NULL;
}

static int mode_attach(void) {
    pthread_t th[4];
    for (int i = 0; i < 4; i++) pthread_create(&th[i], NULL, ticker, NULL);
    printf("ready %d\n", getpid());
    fflush(stdout);
    for (long n = 0;; n++) {
        printf("tick %ld %ld\n", n, ticks);
        fflush(stdout);
        usleep(10000);
    }
}

// ---- stepping ------------------------------------------------------------------------

NOINLINE long step_body(long n) {
    long a = 1, b = 0;
    for (long i = 0; i < n; i++) {
        b += a * i;
        if (b & 1) a = leaf(a) & 0xffff; else a ^= i;
    }
    return a + b;
}

// ---- signals racing with breakpoints -------------------------------------------------------

static volatile long alrm_count;
static void on_alrm(int s) { (void)s; alrm_count++; }

static int mode_sigloop(int n) {
    signal(SIGUSR1, on_usr1);
    signal(SIGALRM, on_alrm);
    struct itimerval it = {{0, 100}, {0, 100}};
    setitimer(ITIMER_REAL, &it, NULL);
    for (int i = 0; i < n; i++) {
        hit(i);
        for (volatile int k = 0; k < 20000; k++) {}
    }
    struct itimerval off = {{0, 0}, {0, 0}};
    setitimer(ITIMER_REAL, &off, NULL);
    if (counter != (long)n * (n - 1) / 2) return 100;
    if (alrm_count == 0) return 101;
    return usr1_count;
}

static void *exec_thread(void *arg) {
    (void)arg;
    usleep(10000);
    execl("/proc/self/exe", "inferior", "exit", "6", (char *)NULL);
    return NULL;
}

// ---- leader exit -----------------------------------------------------------------------

static void *late_exit(void *arg) {
    (void)arg;
    usleep(200000);
    hit(5);
    exit(3);
}

int main(int argc, char **argv) {
    const char *mode = argc > 1 ? argv[1] : "exit";
    int a2 = argc > 2 ? atoi(argv[2]) : 0;
    int a3 = argc > 3 ? atoi(argv[3]) : 0;
    if (!strcmp(mode, "exit")) return a2;
    if (!strcmp(mode, "loop")) {
        for (int i = 0; i < a2; i++) hit(i);
        return counter == (long)a2 * (a2 - 1) / 2 ? 0 : 1;
    }
    if (!strcmp(mode, "args")) {
        long r = add_args(1, 2, 3, 4, 5, 6);
        double d = fp_fn(1.5);
        return (r == 21 && d == 3.0) ? 0 : 1;
    }
    if (!strcmp(mode, "many")) {
        f0(); f1(); f2(); f3(); f4(); f5(); f6(); f7(); f8(); f9(); f10(); f11();
        f12(); f13(); f14(); f15(); f16(); f17(); f18(); f19(); f20(); f21(); f22(); f23();
        return counter == 276 ? 0 : 1;
    }
    if (!strcmp(mode, "text")) return text_fn() == 1111 ? 0 : (int)(text_fn() % 100);
    if (!strcmp(mode, "data")) { hit(0); return strcmp((char *)rw_data, "patched!") == 0 ? 42 : 7; }
    if (!strcmp(mode, "watch")) {
        for (int i = 0; i < 3; i++) write_watched(100 + i);
        return watched == 102 ? 0 : 1;
    }
    if (!strcmp(mode, "segv")) { *(volatile int *)0x1234 = 1; return 0; }
    if (!strcmp(mode, "abort")) abort();
    if (!strcmp(mode, "step")) return (int)(step_body(a2) & 0x3f);
    if (!strcmp(mode, "calls")) {
        long r = caller(3);
        r += recurse(5);
        return r == 10 + 13 + 5 ? 0 : 1;
    }
    if (!strcmp(mode, "threads")) return mode_threads(a2, a3);
    if (!strcmp(mode, "storm")) return mode_storm(a2, a3);
    if (!strcmp(mode, "blocked")) return mode_blocked(a2);
    if (!strcmp(mode, "spin")) for (;;) __asm__ volatile("");
    if (!strcmp(mode, "spin_threads")) {
        pthread_t th;
        for (int i = 0; i < a2; i++) pthread_create(&th, NULL, spin_main, NULL);
        spin_main(NULL);
    }
    if (!strcmp(mode, "pause")) for (;;) pause();
    if (!strcmp(mode, "blockall_spin")) { block_all(); for (;;) __asm__ volatile(""); }
    if (!strcmp(mode, "blockall_pause")) { block_all(); for (;;) pause(); }
    if (!strcmp(mode, "signals")) return mode_signals();
    if (!strcmp(mode, "exec")) {
        execl("/proc/self/exe", "inferior", "exit", "5", (char *)NULL);
        return 99;
    }
    if (!strcmp(mode, "fork")) {
        pid_t c = fork();
        if (c == 0) { hit(1); _exit(7); }
        int st = 0;
        waitpid(c, &st, 0);
        hit(2);
        return WIFEXITED(st) ? WEXITSTATUS(st) + 1 : 99;
    }
    if (!strcmp(mode, "vfork")) {
        pid_t c = vfork();
        if (c == 0) _exit(9);
        int st = 0;
        waitpid(c, &st, 0);
        hit(3);
        return WIFEXITED(st) ? WEXITSTATUS(st) + 1 : 99;
    }
    if (!strcmp(mode, "attach")) return mode_attach();
    if (!strcmp(mode, "leader_exit")) {
        pthread_t th;
        pthread_create(&th, NULL, late_exit, NULL);
        pthread_exit(NULL);
    }
    if (!strcmp(mode, "sleep")) { sleep(a2); return 0; }
    if (!strcmp(mode, "sigloop")) return mode_sigloop(a2);
    if (!strcmp(mode, "thread_exec")) {
        pthread_t th[3];
        pthread_create(&th[0], NULL, exec_thread, NULL);
        pthread_create(&th[1], NULL, spin_main, NULL);
        pthread_create(&th[2], NULL, spin_main, NULL);
        for (;;) pause();
    }
    return 100;
}
