// C++: namespaces, classes with methods defined out of line, templates,
// an anonymous namespace, static members, inlining at -O2.
#include <cstdio>

namespace outer {
namespace inner {

class Widget {
public:
    Widget(int v);
    int value() const;
    int scaled(int k) const;
    static int instances;
private:
    int v_;
};

int Widget::instances = 0;

Widget::Widget(int v) : v_(v) { ++instances; }

int Widget::value() const { return v_; }

__attribute__((noinline)) int Widget::scaled(int k) const { return v_ * k + instances; }

template <typename T>
struct Box {
    T item;
    __attribute__((noinline)) T get() const { return item; }
    static inline T twice(T x) { return x + x; }
};

}  // namespace inner

inline int add_one(int x) { return x + 1; }

__attribute__((noinline)) int deep(int x) { return add_one(inner::Box<int>::twice(x)) * 3; }

}  // namespace outer

namespace {
__attribute__((noinline)) int anon_fn(int x) { return x ^ 0x5a; }
int anon_var = 11;
}

template <typename T>
__attribute__((noinline)) T tmax(T a, T b) { return a > b ? a : b; }

struct Plain { long a; double b; };

int main(int argc, char**) {
    outer::inner::Widget w(argc);
    outer::inner::Box<int> bi{argc};
    outer::inner::Box<long> bl{argc * 2L};
    Plain pl{argc, 1.5};
    int r = w.scaled(3) + bi.get() + (int)bl.get() + outer::deep(argc) + anon_fn(argc) + anon_var;
    r += tmax(argc, 4) + (int)tmax(2.5, 1.0) + (int)pl.a;
    std::printf("%d\n", r);
    return 0;
}
