// Test program for the ldb-cxx oracle (tests/oracle.rs): standard-library
// values that gdb's libstdc++ pretty printers show, in globals (kept at -O2:
// external linkage) and in locals of `locals` (kept in memory by `keep`).
// At the call of `marker`, gdb prints each and dumps memory; the test
// renders each through ldb-fmt + ldb-cxx and compares.
#include <array>
#include <atomic>
#include <deque>
#include <forward_list>
#include <functional>
#include <list>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <span>
#include <string>
#include <string_view>
#include <tuple>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <variant>
#include <vector>

struct P {
  int a;
  char b;
};
struct Node {
  int v;
  Node *next;
};
enum class Color { Red, Green, Blue };
struct Holder {
  std::vector<int> v{4, 5};
  std::map<int, int> m{{1, 2}};
  std::string s = "held";
  std::optional<int> o = 9;
  std::list<P> l{{1, 'a'}};
};
struct alignas(32) Wide {
  long double x;
  int y;
};

extern "C" __attribute__((noinline)) void marker() { asm volatile("" ::: "memory"); }
template <typename T> __attribute__((always_inline)) inline void keep(T &x) {
  asm volatile("" : : "r"(&x) : "memory");
}
int add1(int x) { return x + 1; }

// Sequences.
std::vector<int> g_vi{1, 2, 3};
std::vector<int> g_vempty;
std::vector<int> g_vlarge;
std::vector<double> g_vd{1.5, -2.25, 1e100, 0.1};
std::vector<char> g_vc{'h', 'i'};
std::vector<bool> g_vb{true, false, true, true, false, false, false, false, true};
std::vector<bool> g_vbempty;
std::vector<bool> g_vblarge;
std::vector<std::string> g_vs{"a", "bb", "a string longer than fifteen characters"};
std::vector<P> g_vp{{1, 'x'}, {2, 'y'}};
std::vector<std::vector<int>> g_vv{{1}, {}, {2, 3}};
std::vector<std::map<int, std::string>> g_vm{{{1, "x"}}, {{2, "y"}, {3, "z"}}};
std::vector<Color> g_vcol{Color::Red, Color::Blue};
std::vector<const char *> g_vcp{nullptr};
std::vector<Node *> g_vnp{nullptr, nullptr};

// Strings.
std::string g_s_empty;
std::string g_s_short = "hi";
std::string g_s_15 = "fifteen chars!!";
std::string g_s_16 = "sixteen chars!!!";
std::string g_s_long = "a much longer string that goes to the heap";
std::string g_s_nul("a\0b", 3);
std::string g_s_esc = "tab\tquote\"back\\slash\n";
std::wstring g_ws = L"wide";
std::u16string g_u16 = u"sixteen";
std::u32string g_u32 = U"thirty-two";
std::u8string g_u8 = u8"eight";
std::string_view g_sv = "view";
std::string_view g_sv_empty;

// Arrays and spans.
std::array<int, 3> g_ar{7, 8, 9};
std::array<int, 0> g_ar0;
std::array<std::string, 2> g_ars{"one", "two"};
std::array<std::array<int, 2>, 2> g_arar{{{1, 2}, {3, 4}}};
int g_raw[4] = {1, 2, 3, 4};
std::span<int> g_span(g_raw, 4);
std::span<int, 2> g_span2(g_raw, 2);
std::span<int> g_span_empty;

// Lists.
std::list<int> g_li{4, 5, 6};
std::list<int> g_li_empty;
std::list<int> g_li_large;
std::list<std::string> g_ls{"x", "yy"};
std::list<Wide> g_lw{{1.5L, 2}};
std::forward_list<int> g_fl{10, 11};
std::forward_list<int> g_fl_empty;
std::forward_list<std::string> g_fls{"f", "g"};

// Deques.
std::deque<int> g_dq;
std::deque<int> g_dq_empty;
std::deque<std::string> g_dqs{"d", "e"};
std::deque<P> g_dqp;
std::deque<long double> g_dqld{1.0L, 2.5L};

// Trees.
std::map<int, std::string> g_m{{1, "a"}, {2, "b"}};
std::map<int, int> g_m_empty;
std::map<int, int> g_m_large;
std::multimap<int, int> g_mm{{1, 1}, {1, 2}, {0, 5}};
std::set<std::string> g_set{"design", "lobby"};
std::set<int> g_set_large;
std::multiset<int> g_ms{3, 3, 4};
std::map<int, P> g_mp{{1, {2, 'q'}}};
std::map<std::string, std::vector<int>> g_msv{{"k", {1, 2}}, {"l", {}}};
std::map<std::string, std::map<int, int>> g_mmap{{"outer", {{1, 2}, {3, 4}}}};
std::map<Color, double> g_mcol{{Color::Green, 0.5}};
std::set<long double> g_setld{1.25L, -3.5L};

// Hash tables.
std::unordered_map<int, int> g_um{{1, 10}, {2, 20}};
std::unordered_map<int, int> g_um_empty;
std::unordered_map<int, int> g_um_large;
std::unordered_set<int> g_us{5, 6};
std::unordered_map<std::string, std::string> g_ums{{"key", "value"}};
std::unordered_multimap<int, int> g_umm{{1, 1}, {1, 2}};
std::unordered_multiset<int> g_umset{7, 7};
std::unordered_set<std::string> g_uss{"hash"};
std::unordered_set<long double> g_usld{2.5L};

// Smart pointers.
std::unique_ptr<int> g_up = std::make_unique<int>(42);
std::unique_ptr<Node> g_upn;
std::unique_ptr<int[]> g_upa(new int[3]{1, 2, 3});
std::unique_ptr<std::string> g_ups = std::make_unique<std::string>("owned");
std::shared_ptr<int> g_sp1 = std::make_shared<int>(7);
std::shared_ptr<int> g_sp2 = g_sp1;
std::weak_ptr<int> g_wp = g_sp1;
std::shared_ptr<int> g_spe;
std::weak_ptr<int> g_wpe;
std::weak_ptr<int> g_wexp;
std::shared_ptr<std::string> g_sps = std::make_shared<std::string>("shared");

// Wrappers.
std::optional<int> g_op = 5;
std::optional<int> g_opn;
std::optional<std::string> g_ops = "opt";
std::optional<P> g_opp = P{3, 'z'};
std::pair<int, double> g_pr{1, 2.5};
std::pair<std::string, int> g_prs{"first", 2};
std::tuple<int, char, double> g_tu{1, 'x', 3.5};
std::tuple<> g_tu0;
std::tuple<std::string, int> g_tus{"t", 4};
std::variant<int, std::string> g_va = std::string("var");
std::variant<int, std::string> g_va2 = 17;
std::variant<int, P> g_vap = P{8, 'w'};
std::function<int(int)> g_fn = add1;
std::function<void()> g_fne;
std::atomic<int> g_at{9};
std::atomic<long> g_atl{-5};
std::atomic<bool> g_atb{true};
std::atomic<int *> g_atp{nullptr};
std::atomic<double> g_atd{1.5};
Holder g_holder;
std::vector<Holder> g_vholder(2);

__attribute__((noinline)) void locals() {
  std::vector<int> l_v{9, 8, 7, 6};
  std::string l_s = "local string";
  std::map<std::string, int> l_m{{"a", 1}, {"b", 2}, {"c", 3}};
  std::list<std::string> l_l{"p", "q"};
  std::unordered_map<std::string, std::vector<int>> l_u{{"u", {1, 2, 3}}};
  std::optional<std::map<int, int>> l_o{std::map<int, int>{{5, 6}}};
  std::deque<std::string> l_d{"dd"};
  std::set<int> l_set{1, 2, 3, 4, 5};
  keep(l_v);
  keep(l_s);
  keep(l_m);
  keep(l_l);
  keep(l_u);
  keep(l_o);
  keep(l_d);
  keep(l_set);
  marker();
  keep(l_v);
  keep(l_s);
  keep(l_m);
  keep(l_l);
  keep(l_u);
  keep(l_o);
  keep(l_d);
  keep(l_set);
}

int main() {
  g_vi.reserve(4);
  for (int i = 0; i < 1000; i++) g_vlarge.push_back(i * 3);
  for (int i = 0; i < 200; i++) g_vblarge.push_back(i % 3 == 0);
  for (int i = 0; i < 300; i++) g_li_large.push_back(-i);
  for (int i = 0; i < 300; i++) g_dq.push_back(i);
  for (int i = 0; i < 200; i++) g_dq.push_front(-i - 1);
  for (int i = 0; i < 40; i++) g_dqp.push_front(P{i, char('a' + i % 26)});
  for (int i = 0; i < 500; i++) g_m_large[i * 7 % 500] = i;
  for (int i = 0; i < 300; i++) g_set_large.insert(i * 13 % 1000);
  for (int i = 0; i < 200; i++) g_um_large[i] = -i;
  {
    auto t = std::make_shared<int>(1);
    g_wexp = t;
  }
  g_upa[1] = 20;
  locals();
  return 0;
}
