// C++ inferior of the print tests (tests/print.rs): standard-library containers, smart
// pointers and optionals in expressions (`ldb print 'v[i]'`, `p->m`, `*o`). The tests
// stop at the `return` of Box::pick.
#include <deque>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <vector>

struct P {
    int a;
    char b;
};

std::vector<int> g_vi{10, 20, 30, 40, 50};
std::vector<P> g_vp{{1, 'x'}, {2, 'y'}};
std::vector<std::vector<int>> g_vv{{1}, {}, {2, 3}};
std::vector<std::string> g_vs{"a", "a string longer than fifteen characters"};
std::vector<bool> g_vb{true, false, true, true};
std::string g_s = "hello";
std::deque<int> g_dq;
std::unique_ptr<P> g_up = std::make_unique<P>(P{8, 'u'});
std::unique_ptr<P> g_upnull;
std::shared_ptr<P> g_shp = std::make_shared<P>(P{9, 's'});
std::optional<P> g_op = P{11, 'o'};
std::map<int, int> g_m{{1, 2}};

struct Box {
    std::vector<int> items{3, 1, 4, 1, 5};
    std::unique_ptr<P> owned = std::make_unique<P>(P{13, 'b'});
    __attribute__((noinline)) int pick(const std::vector<int> &v, int i);
};

int Box::pick(const std::vector<int> &v, int i) {
    int r = v.data()[i] + items.data()[i];
    return r;  // STOP
}

int main() {
    for (int i = 0; i < 300; i++) g_dq.push_back(i);
    std::vector<int> local{5, 6, 7};
    Box b;
    return b.pick(local, 2) == 0;
}
