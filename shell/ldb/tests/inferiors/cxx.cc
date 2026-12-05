// C++ inferior of the ldb end-to-end tests: namespaces, classes, templates.
#include <cstdio>
#include <vector>
namespace geo {
struct Shape {
    virtual ~Shape() {}
    virtual int area() const = 0;
};
struct Rect : Shape {
    int w, h;
    Rect(int w, int h) : w(w), h(h) {}
    __attribute__((noinline)) int area() const override { return w * h; }
};
template <typename T> __attribute__((noinline)) T total(const std::vector<T *> &v) {
    T sum = 0;
    for (auto *p : v) sum += *p;
    return sum;
}
namespace detail {
__attribute__((noinline)) int crash_here(const Shape *s) { return s->area(); }
}
}  // namespace geo
int main(int argc, char **) {
    geo::Rect r(3, 4);
    std::printf("area %d\n", r.area());
    int a = 1, b = 2;
    std::vector<int *> v{&a, &b, nullptr};
    if (argc > 1) return geo::total(v);
    return geo::detail::crash_here(nullptr);
}
