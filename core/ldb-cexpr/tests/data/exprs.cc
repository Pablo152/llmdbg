// Test program for the ldb-cexpr oracle (tests/oracle.rs), C++ part: gdb
// stops in `marker`, goes up to `geo::Rect::area` and prints there.
#include <cstdint>

__attribute__((noinline)) void marker(const void *a) {
    __asm__ volatile("" : : "r"(a) : "memory");
}

namespace geo {
struct Point {
    int x, y;
};
class Shape {
public:
    virtual ~Shape() {}
    int id;
    static int count;
};
int Shape::count = 7;
int g_scale = 3;
enum class Color { Red, Green = 4, Blue };
Color g_color = Color::Blue;
class Rect : public Shape {
public:
    Point lo, hi;
    int &ref;
    bool filled;
    explicit Rect(int &r) : ref(r), filled(true) {}
    __attribute__((noinline)) int area() const;
};
int Rect::area() const {
    int w = hi.x - lo.x;
    int h = hi.y - lo.y;
    marker(this);
    return w * h + ref;
}
}  // namespace geo

struct Base1 {
    int b1;
};
struct Base2 {
    int b2;
    double w;
};
struct Multi : Base1, Base2 {
    int m;
    bool flag;
};

int g_value = 10;
int &g_ref = g_value;
geo::Point g_points[3] = {{1, 2}, {3, 4}, {5, 6}};
Multi g_multi;
std::uint8_t g_u8 = 200;
bool g_on = true;
const char *g_name = "geo";
long g_big = 1L << 40;

int main() {
    g_multi.b1 = 1;
    g_multi.b2 = 2;
    g_multi.w = 0.25;
    g_multi.m = 3;
    g_multi.flag = true;
    geo::Rect r(g_value);
    r.id = 5;
    r.lo = {1, 2};
    r.hi = {11, 22};
    return r.area() == 0;
}
