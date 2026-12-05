// Test program for the ldb-cexpr oracle (tests/oracle.rs), C++ standard
// library part: gdb stops in `marker`, goes up to `Box::use` and evaluates
// expressions on containers there (with libstdc++'s xmethods for `v[i]`,
// `*p`, `p->m`; the raw members for what they lack). Globals have external
// linkage, so they survive -O2.
#include <array>
#include <deque>
#include <list>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <span>
#include <string>
#include <string_view>
#include <vector>

__attribute__((noinline)) void marker(const void *a) {
    __asm__ volatile("" : : "r"(a) : "memory");
}

struct P {
    int a;
    char b;
};
struct Q {
    int x;
    P p;
    std::vector<int> v;
};

std::vector<int> g_vi{10, 20, 30, 40, 50};
std::vector<int> g_vempty;
std::vector<P> g_vp{{1, 'x'}, {2, 'y'}, {3, 'z'}};
std::vector<std::vector<int>> g_vv{{1}, {}, {2, 3}};
std::vector<std::string> g_vs{"a", "bb", "a string longer than fifteen characters"};
std::vector<bool> g_vb{true, false, true, true, false, false, false, false, true, true};
std::vector<double> g_vd{1.5, -2.25};
std::vector<Q> g_vq{{1, {2, 'q'}, {7, 8, 9}}, {4, {5, 'r'}, {}}};
std::string g_s = "hello";
std::string g_slong = "a much longer string that goes to the heap";
std::string_view g_sv = "view text";
std::array<int, 4> g_ai{1, 2, 3, 4};
std::array<P, 2> g_ap{{{5, 'p'}, {6, 'q'}}};
std::array<int, 0> g_a0;
std::span<int> g_spn;
std::span<int, 3> g_spn3{g_vi.data() + 1, 3};
std::deque<int> g_dq;
std::deque<P> g_dqp{{7, 'd'}, {8, 'e'}};
std::unique_ptr<P> g_up = std::make_unique<P>(P{8, 'u'});
std::unique_ptr<P> g_upnull;
std::unique_ptr<int[]> g_uarr(new int[3]{100, 200, 300});
std::unique_ptr<std::vector<int>> g_upv = std::make_unique<std::vector<int>>(3, 7);
std::shared_ptr<P> g_shp = std::make_shared<P>(P{9, 's'});
std::shared_ptr<P> g_shnull;
std::weak_ptr<P> g_wp = g_shp;
std::vector<std::unique_ptr<P>> g_vup;
std::optional<P> g_op = P{11, 'o'};
std::optional<int> g_oi = 42;
std::optional<int> g_onone;
std::map<int, int> g_m{{1, 2}};
std::list<int> g_l{1, 2};
std::set<int> g_set{1};
int g_i = 2;

struct Box {
    std::vector<int> items{3, 1, 4, 1, 5};
    std::unique_ptr<P> owned = std::make_unique<P>(P{13, 'b'});
    __attribute__((noinline)) int use(const std::vector<int> &v, std::deque<int> &d, int i);
};

int Box::use(const std::vector<int> &v, std::deque<int> &d, int i) {
    marker(&v);
    return v.data()[i] + d.front() + items.data()[i];
}

Box g_box;

int main() {
    for (int i = 0; i < 300; i++) g_dq.push_back(i);
    g_spn = std::span<int>(g_vi);
    g_vup.push_back(std::make_unique<P>(P{12, 'v'}));
    g_vup.push_back(nullptr);
    std::vector<int> local{5, 6, 7};
    return g_box.use(local, g_dq, g_i) == 0;
}
