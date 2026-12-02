// Second C++ unit sharing types with prog.cc (for type units).
namespace outer { namespace inner {
template <typename T> struct Box { T item; __attribute__((noinline)) T get() const { return item; } static inline T twice(T x) { return x + x; } };
} }
struct Plain { long a; double b; };
__attribute__((noinline)) long use_box(long v) {
    outer::inner::Box<long> b{v};
    Plain p{v, 2.0};
    return b.get() + p.a;
}
