// Test program for the ldb-dwarf oracle test: C++ entries.
#include <cstdio>
#include <map>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

namespace outer {
namespace inner {
template <typename T, int N>
struct Box {
  T items[N];
  static constexpr int size = N;
  T sum() const { T s{}; for (int i = 0; i < N; i++) s += items[i]; return s; }
  virtual ~Box() = default;
};
}  // namespace inner

class Shape {
 public:
  explicit Shape(std::string n) : name_(std::move(n)) {}
  virtual ~Shape() = default;
  virtual double area() const = 0;
  const std::string &name() const { return name_; }
 private:
  std::string name_;
};

class Circle final : public Shape {
 public:
  explicit Circle(double r) : Shape("circle"), r_(r) {}
  double area() const override { return 3.14159 * r_ * r_; }
 private:
  double r_;
};

enum class Kind : unsigned char { A = 1, B = 2, C = 250 };
}  // namespace outer

template <typename... Args>
static int count_args(Args &&...args) { return sizeof...(args); }

static thread_local int tl = 3;
int global_counter = 0;

int main(int argc, char **argv) {
  using namespace outer;
  std::vector<std::unique_ptr<Shape>> shapes;
  for (int i = 0; i < argc + 2; i++) shapes.push_back(std::make_unique<Circle>(i + 0.5));
  double total = 0;
  for (auto &s : shapes) total += s->area();
  inner::Box<int, 4> b;
  for (int i = 0; i < 4; i++) b.items[i] = i == 2 ? argc : i + 1;
  inner::Box<double, 2> d;
  d.items[0] = 1.5;
  d.items[1] = total;
  std::map<std::string, int> m;
  m["x"] = argc;
  auto lambda = [&](int k) { return m["x"] * k + b.sum(); };
  Kind k = argc > 1 ? Kind::C : Kind::A;
  try {
    if (argc > 5) throw std::runtime_error("too many");
  } catch (const std::exception &e) {
    std::puts(e.what());
  }
  global_counter += lambda(3) + count_args(1, 'c', 2.0, argv) + static_cast<int>(k) + tl;
  std::printf("%f %d %s\n", d.sum(), global_counter, shapes[0]->name().c_str());
  return 0;
}
