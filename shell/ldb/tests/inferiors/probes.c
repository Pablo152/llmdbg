/* Inferior of the experiment tests (shell/ldb/tests/experiment.rs): a function called
 * many times with known values from known callers, in several modes.
 *
 *   probes basic     200 calls of score(): r->value = (7 i) mod 13, except call 138
 *                    (i = 137) with 99999; callers: from_a (i % 4 == 0, 50 calls),
 *                    from_b (i % 4 == 1, 50), from_c -> from_b (100)
 *   probes threads   4 threads, 50 calls each (weight 3)
 *   probes crash     30 calls, then a NULL write (SIGSEGV)
 *   probes slow      a call every millisecond, forever
 *   probes hot N     N calls as fast as it can (for overhead measurements)
 *   probes reenter   3 calls of guard(), whose first call re-enters it by a tail call
 *                    from guard_init, as glibc 2.44's free does on the first free of a
 *                    thread (free -> jmp tcache_free_init -> jmp free): 4 entries
 */
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

struct rec {
    int id;
    long value;
    const char *tag;
    double ratio;
};

long total;
int counter;
static const char *tags[] = {"red", "green", "blue"};

__attribute__((noinline)) long score(struct rec *r, int weight) {
    long s = r->value * weight;
    total += s;
    counter++;
    return s;
}

__attribute__((noinline)) void from_a(struct rec *r) { score(r, 1); }
__attribute__((noinline)) void from_b(struct rec *r) { score(r, 2); }
__attribute__((noinline)) void from_c(struct rec *r) { from_b(r); }

/* guard(p): ++*p, after a one-time set-up reached by a tail jump that jumps back to
 * guard's entry. In assembly so that the jumps are the same whatever the compiler and
 * optimisation; no DWARF, like libc's free. */
long guard_calls;
int guard_ready;
void guard(long *p);
__asm__(".text\n"
        ".globl guard\n"
        ".type guard, @function\n"
        "guard:\n"
        "  cmpl $0, guard_ready(%rip)\n"
        "  je guard_init\n"
        "  addq $1, guard_calls(%rip)\n"
        "  addq $1, (%rdi)\n"
        "  ret\n"
        ".size guard, .-guard\n"
        ".type guard_init, @function\n"
        "guard_init:\n"
        "  movl $1, guard_ready(%rip)\n"
        "  jmp guard\n"
        ".size guard_init, .-guard_init\n");

static void *worker(void *arg) {
    int k = (int)(long)arg;
    for (int i = 0; i < 50; i++) {
        struct rec r = {1000 * k + i, i % 5, tags[k % 3], 0.25 * i};
        score(&r, 3);
    }
    return NULL;
}

int main(int argc, char **argv) {
    const char *mode = argc > 1 ? argv[1] : "basic";
    if (!strcmp(mode, "threads")) {
        pthread_t t[4];
        for (long k = 0; k < 4; k++)
            pthread_create(&t[k], NULL, worker, (void *)k);
        for (int k = 0; k < 4; k++)
            pthread_join(t[k], NULL);
    } else if (!strcmp(mode, "crash")) {
        for (int i = 0; i < 40; i++) {
            struct rec r = {i, i, tags[i % 3], 1.0};
            from_a(&r);
            if (i == 29)
                *(volatile int *)(long)(r.value * 0) = 1; /* SIGSEGV after 30 calls */
        }
    } else if (!strcmp(mode, "hot")) {
        long n = argc > 2 ? atol(argv[2]) : 100000;
        for (long i = 0; i < n; i++) {
            struct rec r = {(int)i, i % 10, tags[i % 3], 0.0};
            from_a(&r);
        }
    } else if (!strcmp(mode, "reenter")) {
        long n = 0;
        for (int i = 0; i < 3; i++)
            guard(&n);
        printf("guard %ld %ld\n", n, guard_calls);
    } else if (!strcmp(mode, "slow")) {
        for (int i = 0;; i++) {
            struct rec r = {i, i % 7, tags[i % 3], 0.0};
            from_a(&r);
            usleep(1000);
        }
    } else {
        for (int i = 0; i < 200; i++) {
            struct rec r = {i, (7 * i) % 13, tags[i % 3], i / 4.0};
            if (i == 137)
                r.value = 99999;
            if (i % 4 == 0)
                from_a(&r);
            else if (i % 4 == 1)
                from_b(&r);
            else
                from_c(&r);
        }
    }
    printf("total %ld counter %d\n", total, counter);
    return 0;
}
