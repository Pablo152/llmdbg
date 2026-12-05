// C++ values for the ldb-fmt oracle test (tests/oracle.rs).
#include <cstddef>
#include <cstdint>

namespace ns {
struct Inner { int a; double b; };
}

struct Base { int b; Base(int x) : b(x) {} };
struct Base2 { short s; Base2() : s(-2) {} };
struct Derived : Base, Base2 { int d; Derived() : Base(10), d(20) {} };
struct Poly { virtual ~Poly() {} int p = 5; };
struct Poly2 : Poly { int q = 6; };
class Klass {
 public:
  int pub = 1;
  static int stat;
  int method() { return pub; }
 private:
  double priv = 2.5;
};
int Klass::stat = 99;
enum class Scoped : short { Lo = -1, Mid = 0, Hi = 1 };
enum Plain { P0, P1 };
template <typename T, int N> struct Arr { T v[N]; int n = N; };
struct WithRef { int &r; const ns::Inner &ir; };
struct VBase : virtual Base { int vb = 3; VBase() : Base(30) {} };
struct Mixed { bool flag; char c; long long ll; unsigned u : 4; Scoped sc; };

int add(int a, int b) { return a + b; }

int g_target = 77;
ns::Inner g_inner = { 3, 4.5 };
Derived g_derived;
Poly2 g_poly;
Klass g_klass;
Scoped g_scoped = Scoped::Lo;
Plain g_plain = P1;
Arr<int, 3> g_arr3 = { { 7, 8, 9 } };
Arr<double, 2> g_arrd = { { 0.5, 1.5 } };
WithRef g_withref = { g_target, g_inner };
int &g_ref = g_target;
int &&g_rref = 5;
Mixed g_mixed = { true, 'm', -9, 9, Scoped::Hi };
VBase g_vbase;
int ns::Inner::*g_memptr = &ns::Inner::a;
decltype(nullptr) g_nullptr = nullptr;
bool g_bool = false;
const char *g_cstr = "c++ string";
int (*g_fptr)(int, int) = add;
Base *g_pbase = &g_derived;
char16_t g_c16 = u'q';
wchar_t g_wc = L'z';

void marker() {}

int locals(int arg) {
  ns::Inner li = { arg, 0.25 };
  int &lr = li.a;
  Derived ld;
  Arr<char, 4> lca = { { 'a', 'b', 'c', 0 } };
  marker();
  return li.a + lr + ld.d + lca.v[0];
}

int main() { return locals(4) > 0 ? 0 : 1; }
