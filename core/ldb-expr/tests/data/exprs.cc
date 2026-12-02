// C++ test program for the ldb-expr oracles: virtual inheritance (member
// locations as expressions), references, lambdas, and enough standard
// library templates to produce thousands of location expressions at -O2.

#include <map>
#include <string>
#include <vector>
#include <algorithm>
#include <memory>

#define NOINLINE __attribute__((noinline))

volatile int sink;
NOINLINE void marker(int id) { sink = id; asm volatile("" ::: "memory"); }

struct Base { long base_v = 7; virtual ~Base() {} virtual long get() const { return base_v; } };
struct Left : virtual Base { long left_v = 11; long get() const override { return left_v + base_v; } };
struct Right : virtual Base { long right_v = 13; };
struct Diamond : Left, Right { long diamond_v = 17; long get() const override { return diamond_v + left_v + right_v + base_v; } };

NOINLINE long use_diamond(const Diamond &dref, long dk) {
    long dd_sum = dref.get() + dk;
    const Base &db_ref = dref;
    marker(1);
    return dd_sum + db_ref.base_v;
}

NOINLINE long use_vector(std::vector<long> &vv, int vk) {
    long vv_sum = 0;
    for (long &x : vv) { x += vk; vv_sum += x; }
    std::sort(vv.begin(), vv.end(), [vk](long a, long b) { return (a ^ vk) < (b ^ vk); });
    marker(2);
    return vv_sum + vv.front();
}

NOINLINE size_t use_map(std::map<std::string, int> &mm, const std::string &mkey) {
    mm[mkey] += 3;
    auto mit = mm.find(mkey);
    size_t m_len = mit == mm.end() ? 0 : mit->first.size() + mit->second;
    marker(3);
    return m_len + mm.size();
}

template <typename T> NOINLINE T tsum(const T *tp, int tn) {
    T t_acc = T();
    for (int ti = 0; ti < tn; ti++) t_acc = t_acc + tp[ti];
    return t_acc;
}

struct Point { int px, py; Point operator+(Point o) const { return {px + o.px, py + o.py}; } };

int main(int argc, char **) {
    Diamond dia;
    long r = use_diamond(dia, argc);
    std::vector<long> v{5, 3, 9, 1, argc};
    r += use_vector(v, argc);
    std::map<std::string, int> m{{"one", 1}, {"two", 2}};
    r += (long)use_map(m, std::string("three") + std::to_string(argc));
    double ds[3] = {1.5, 2.5, argc + 0.0};
    Point pts[2] = {{1, 2}, {argc, 4}};
    r += (long)tsum(ds, 3) + tsum(pts, 2).py;
    auto up = std::make_unique<Left>();
    r += up->get();
    return (int)(r & 1);
}
