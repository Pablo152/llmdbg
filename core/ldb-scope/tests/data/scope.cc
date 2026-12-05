// Test program for the ldb-scope oracle: classes, `this`, namespaces,
// templates, lambdas, inline member functions, static members.
#include <cstdio>

namespace geo {
struct Vec {
  int x, y;
  Vec(int a, int b) : x(a), y(b) {}
  int dot(const Vec &o) const
  {
    int d = x * o.x + y * o.y;
    return d;
  }
  static int made;
};
int Vec::made = 0;

template <typename T>
T clamp(T v, T lo, T hi)
{
  T r = v;
  if (r < lo)
    r = lo;
  if (r > hi)
    r = hi;
  return r;
}

class Shape {
public:
  explicit Shape(int n) : sides(n) { ++Vec::made; }
  virtual ~Shape() {}
  virtual int area(int scale) const;
  int sides;
};

int Shape::area(int scale) const
{
  int base = sides * scale;
  {
    int bonus = clamp(base, 0, 50);
    base += bonus;
  }
  return base;
}
} // namespace geo

static int __attribute__((noinline)) apply(int (*fn)(int), int v)
{
  int got = fn(v);
  return got;
}

int main(int argc, char **argv)
{
  using namespace geo;
  Vec a(argc, 2), b(3, argc + 1);
  int d = a.dot(b);
  Shape s(argc + 2);
  int ar = s.area(d);
  auto twice = [d](int v) {
    int w = v * 2 + d;
    return w;
  };
  int t = twice(ar);
  int u = apply([](int v) { return v + 1; }, t);
  double c = clamp(1.5 * argc, 0.0, 10.0);
  (void) argv;
  std::printf("%d %d %d %d %f %d\n", d, ar, t, u, c, Vec::made);
  return u & 1;
}
