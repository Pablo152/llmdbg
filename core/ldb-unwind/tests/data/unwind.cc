// C++ program for the ldb-unwind end-to-end oracle (tests/e2e.rs).
#include <algorithm>
#include <unistd.h>
#include <vector>

extern "C" {
volatile long sink;
__attribute__((noinline)) void bp_here(int id) {
    sink += id;
    __asm__ volatile("" ::: "memory");
}
}

struct Base {
    virtual ~Base() {}
    virtual long run(int n) = 0;
};

struct Deep : Base {
    __attribute__((noinline)) long run(int n) override {
        if (n == 0) {
            bp_here(1);
            return 1;
        }
        long r = run(n - 1) + 1;
        sink += r;
        return r;
    }
};

template <int N> __attribute__((noinline)) long tmpl(long v) {
    long a = v * N + sink, b = v * (N + 1) + sink, c = v * (N + 2) + sink;
    bp_here(2);
    return a * b + c + sink;
}

__attribute__((noinline)) long pressure(long a, long b, long c, long d, long e, long f) {
    long x1 = a * 3 + sink, x2 = b * 5 + sink, x3 = c * 7 + sink;
    long x4 = d * 11 + sink, x5 = e * 13 + sink, x6 = f * 17 + sink;
    bp_here(4);
    return x1 * x2 + x3 * x4 + x5 * x6 + sink;
}

int main() {
    Deep d;
    Base *b = &d;
    b->run(12);
    tmpl<3>(5);
    std::vector<int> v = {5, 3, 7, 1, 8, 2, 6, 4};
    int calls = 0;
    std::sort(v.begin(), v.end(), [&](int x, int y) {
        if (calls++ == 0)
            bp_here(3); // inside std::sort's instantiations
        return x < y;
    });
    pressure(1, 2, 3, 4, 5, 6);
    write(1, "", 0);
    return (int)(sink & 0);
}
