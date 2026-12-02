/* Unit B: a static function with the same name as one in a.c. */
static int helper(int v) { return v - 7; }

static inline __attribute__((always_inline)) int twice(int v) { return v * 2; }

int b_value = 9;

__attribute__((noinline)) int b_entry(int x) {
    volatile int y = twice(x);
    return helper(y) + b_value;
}
