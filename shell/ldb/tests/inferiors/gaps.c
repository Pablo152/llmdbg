/* Inferior of tests/gaps.rs: watchpoints, batch, calls, set and find.
 * Modes (argv[1]): refs (default), loop, threads, segv, lines (150 lines of output). */
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

struct node {
    int key;
    int refs;
    struct node *next;
    char name[16];
};

struct pair {
    short lo;
    short hi;
};

int g_counter;
int g_table[8];
struct node *g_head;
struct pair g_pair;
long g_big[6];
int depth_limit = 3;
unsigned char g_small = 7;
double g_ratio = 0.5;
long g_stats[4];
const char *g_tag = "needle-in-a-haystack";

struct node *make_node(int key) {
    struct node *n = calloc(1, sizeof *n);
    n->key = key;
    n->refs = 1;
    snprintf(n->name, sizeof n->name, "node%d", key);
    printf("made node %d\n", key);
    return n;
}

void hold(struct node *n) {
    n->refs++;
}

void release(struct node *n) {
    n->refs--;
    if (n->refs == 0)
        printf("freed %d\n", n->key);
}

int add(int a, int b) {
    return a + b;
}

long sum6(long a, long b, long c, long d, long e, long f) {
    return a + b + c + d + e + f;
}

char *name_of(struct node *n) {
    return n->name;
}

int crash_it(int *p) {
    return *p;
}

int spin(int n) {
    volatile int x = 0;
    for (;;)
        x += n;
    return x;
}

double half(int x) {
    return x / 2.0;
}

int count_chars(const char *s, int c) {
    int k = 0;
    for (; *s; s++)
        if (*s == c)
            k++;
    return k;
}

short neg_short(void) {
    return -5;
}

void bump(void) {
    g_counter++;
    g_table[3] += 2;
}

void other_bump(void) {
    g_counter += 10;
}

int local_watch(int n) {
    int acc = 0;
    for (int i = 0; i < n; i++)
        acc += i;
    return acc;
}

int check_depth(int d) {
    if (d > depth_limit) {
        printf("too deep: %d > %d\n", d, depth_limit);
        return 1;
    }
    printf("depth ok: %d\n", d);
    return 0;
}

void stop_here(void) {
}

static void *worker(void *arg) {
    struct node *n = arg;
    for (int i = 0; i < 3; i++) {
        hold(n);
        release(n);
    }
    return 0;
}

int main(int argc, char **argv) {
    const char *mode = argc > 1 ? argv[1] : "refs";
    g_stats[2] = 0x5eed1234;
    if (!strcmp(mode, "refs")) {
        struct node *a = make_node(7);
        g_head = a;
        stop_here();
        hold(a);
        release(a);
        hold(a);
        for (int i = 0; i < 5; i++)
            bump();
        other_bump();
        g_pair.hi = 3;
        g_pair.lo = 4;
        release(a);
        int r = local_watch(4);
        release(a);
        int bad = check_depth(5);
        printf("result %d %d %d\n", r, g_counter, bad);
        return 0;
    }
    if (!strcmp(mode, "loop")) {
        for (int i = 0; i < 1000000; i++) {
            g_counter++;
            if (i % 100000 == 0)
                stop_here();
        }
        printf("loop done %d\n", g_counter);
        return 0;
    }
    if (!strcmp(mode, "threads")) {
        struct node *a = make_node(9);
        g_head = a;
        stop_here();
        pthread_t t[2];
        for (int i = 0; i < 2; i++)
            pthread_create(&t[i], 0, worker, a);
        for (int i = 0; i < 2; i++)
            pthread_join(t[i], 0);
        hold(a);
        release(a);
        release(a);
        printf("threads done %d\n", a->refs);
        return 0;
    }
    if (!strcmp(mode, "segv")) {
        g_counter = crash_it(0);
        return 0;
    }
    if (!strcmp(mode, "lines")) {
        for (int i = 1; i <= 150; i++)
            printf("line %d of the report, long enough that 150 of them need more than one answer\n", i);
        return 0;
    }
    return 2;
}
