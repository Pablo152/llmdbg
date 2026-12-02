/* Unit A: globals, statics, a static function also defined in b.c,
   inlining at -O2, a function-local static, thread-local data. */
#include <stdio.h>

int global_counter = 1;
static int file_static = 2;
__thread int tls_value = 3;
const char *greeting = "hello";

struct point { int x, y; };
typedef struct point point_t;
enum color { RED, GREEN, BLUE };

static int helper(int v) { return v * 3 + file_static; }

static inline __attribute__((always_inline)) int sq(int v) { return v * v; }
static inline __attribute__((always_inline)) int sum_sq(int a, int b) { return sq(a) + sq(b); }

int b_entry(int);

__attribute__((noinline)) int compute(int a, int b) {
    static int calls;
    calls++;
    volatile int t = sum_sq(a, b);
    return t + helper(a) + calls;
}

int main(int argc, char **argv) {
    point_t p = { argc, 2 };
    enum color c = GREEN;
    tls_value += argc;
    global_counter += compute(p.x, p.y) + (int)c;
    printf("%s %d\n", greeting, b_entry(global_counter));
    (void)argv;
    return 0;
}
