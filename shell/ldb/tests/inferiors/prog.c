// Test inferior for the ldb end-to-end tests: `prog <mode> [n]`.
// Built by the harness with gcc and clang, -O0 and -O2, PIE and non-PIE, linked with
// libdemo.so. Functions are noinline where a test needs them as real frames; `inl_*`
// are always inlined so that -O2 builds have inlined frames.
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define NOINLINE __attribute__((noinline))
#define INLINE static inline __attribute__((always_inline))

int lib_compute(int x);  // libdemo.so
int lib_crash(int *p);   // libdemo.so

struct item { int key; struct item *next; };

volatile int sink;
int counter;  // a global for `mem counter`

NOINLINE int add(int a, int b) { sink = a; return a + b; }

NOINLINE int target_fn(int i) { counter += i; return add(i, 100); }

NOINLINE int walk(struct item *it) {
    int s = 0;
    while (it) { s += it->key; it = it->next; }
    return s;
}

INLINE int inl_leaf(struct item *it) { return it->key * 3; }
INLINE int inl_mid(struct item *it) { return inl_leaf(it) + 1; }

NOINLINE int use_inline(struct item *it) { return inl_mid(it) + sink; }

NOINLINE int recurse(int n) {
    if (n == 0) return walk((struct item *)0x18);
    return recurse(n - 1) + (int)sink;
}

NOINLINE void spin_forever(void) {
    for (;;) sink++;
}

NOINLINE void do_abort(void) { abort(); }

static pthread_barrier_t bar;

NOINLINE void *worker(void *arg) {
    long i = (long)arg;
    pthread_barrier_wait(&bar);
    for (;;) { sink += (int)i; usleep(1000); }
    return 0;
}

static int cmp_crash(const void *a, const void *b) {
    if (*(const int *)a == 3) *(volatile int *)0 = 1;
    return *(const int *)a - *(const int *)b;
}

int main(int argc, char **argv) {
    const char *mode = argc > 1 ? argv[1] : "segv";
    int n = argc > 2 ? atoi(argv[2]) : 3;
    printf("prog %s %d\n", mode, n);
    fflush(stdout);
    if (!strcmp(mode, "segv")) return walk((struct item *)0x18);
    if (!strcmp(mode, "abort")) { do_abort(); return 0; }
    if (!strcmp(mode, "loop")) { spin_forever(); return 0; }
    if (!strcmp(mode, "recurse")) return recurse(n);
    if (!strcmp(mode, "inline")) return use_inline((struct item *)0x18);
    if (!strcmp(mode, "bp")) {
        int s = 0;
        for (int i = 0; i < n; i++) s += target_fn(i);
        printf("total %d\n", s);
        return 0;
    }
    if (!strcmp(mode, "threads")) {
        pthread_t t[16];
        if (n > 16) n = 16;
        pthread_barrier_init(&bar, 0, n + 1);
        for (long i = 0; i < n; i++) pthread_create(&t[i], 0, worker, (void *)i);
        pthread_barrier_wait(&bar);
        spin_forever();
        return 0;
    }
    if (!strcmp(mode, "lib")) {
        int r = lib_compute(n);
        printf("lib %d\n", r);
        fflush(stdout);
        return lib_crash(0);
    }
    if (!strcmp(mode, "qsort")) {
        int v[] = {5, 4, 3, 2, 1};
        qsort(v, 5, sizeof v[0], cmp_crash);
        return v[0];
    }
    if (!strcmp(mode, "uaf")) {
        int *p = malloc(16);
        free(p);
        return p[1];
    }
    if (!strcmp(mode, "exit")) return n;
    fprintf(stderr, "unknown mode %s\n", mode);
    return 2;
}

// A global with more elements than a value shows at once (value handles).
int squares[40] = {0, 1, 4, 9, 16, 25, 36, 49, 64, 81, 100, 121, 144, 169, 196, 225, 256, 289, 324, 361, 400, 441, 484, 529, 576, 625, 676, 729, 784, 841, 900, 961, 1024, 1089, 1156, 1225, 1296, 1369, 1444, 1521};
