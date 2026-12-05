/* Values for the ldb-fmt oracle test (tests/oracle.rs): globals and locals of
   many types, printed by gdb at the call of `marker` and rendered by ldb-fmt
   from the same bytes. */
#include <complex.h>
#include <float.h>
#include <math.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <uchar.h>
#include <wchar.h>

typedef int myint;
typedef myint myint2;
typedef const volatile myint2 cvint;
typedef unsigned char u8;

enum color { RED, GREEN, BLUE, ALSO_BLUE = 2 };
enum signs { NEG = -3, ZERO = 0, POS = 5 };
enum flags { F_A = 1, F_B = 2, F_C = 4, F_HI = 0x100 };
enum __attribute__((packed)) small { S_ONE = 1, S_TWO = 2, S_BIG = 200 };

struct point { int x, y; };
struct rect { struct point tl, br; const char *label; };
union num { int i; float f; unsigned char b[4]; };
struct bits {
  unsigned a : 3;
  signed b : 5;
  unsigned c : 10;
  bool d : 1;
  enum color e : 2;
  signed long long big : 40;
  unsigned char tail;
};
struct anon {
  int k;
  union { int u_i; float u_f; };
  struct { short s1, s2; };
};
struct node { int v; struct node *next; };
struct flex { int n; int data[]; };
struct withfp { int (*op)(int, int); void (*cb)(void); const char *name; };
struct deep1 { int v; };
struct deep2 { struct deep1 a[2]; struct deep1 b; };
struct deep3 { struct deep2 x; int y; };
struct chars { char c; signed char sc; unsigned char uc; char s[6]; u8 bytes[4]; };

int add(int a, int b) { return a + b; }
void noop(void) {}

/* Globals. */
char g_char = 'A';
signed char g_schar = -5;
unsigned char g_uchar = 250;
short g_short = -12345;
unsigned short g_ushort = 54321;
int g_int = -2147483647 - 1;
unsigned g_uint = 4000000000u;
long g_long = -1234567890123L;
unsigned long long g_ull = 18446744073709551615ull;
__int128 g_i128 = -((__int128)1 << 100);
unsigned __int128 g_u128 = ((unsigned __int128)1 << 127) + 12345;
bool g_bool = true;
wchar_t g_wchar = L'W';
char16_t g_c16 = u'☺';
char32_t g_c32 = U'\U0001F600';
float g_float = 3.14159f;
double g_double = 2.718281828459045;
long double g_ldouble = 1.0L / 3.0L;
__float128 g_f128 = (__float128)1 / 7;
float g_fden = 1e-45f;
double g_dden = 5e-324;
double g_dmax = DBL_MAX;
float g_fmin = FLT_MIN;
double g_negzero = -0.0;
double g_inf = INFINITY;
double g_ninf = -INFINITY;
double g_nan = NAN;
float g_fnan = -NAN;
long double g_linf = INFINITY;
float complex g_cf = 1.5f + 2.0f * I;
double complex g_cd = -0.25 - 4.0 * I;
myint2 g_myint = 42;
cvint g_cvint = 7;
enum color g_color = BLUE;
enum color g_color_bad = (enum color)7;
enum signs g_sign = NEG;
enum signs g_sign_bad = (enum signs)-7;
enum flags g_flags = F_A | F_C;
enum flags g_flags_unk = F_B | 0x10;
enum flags g_flags_zero = 0;
enum small g_small = S_BIG;
struct point g_point = { -1, 2 };
struct rect g_rect = { {1, 2}, {3, 4}, "box" };
union num g_num = { .f = 1.0f };
struct bits g_bits = { 5, -3, 1000, true, BLUE, -123456789012LL, 9 };
struct anon g_anon = { 1, { .u_i = 2 }, { 3, 4 } };
struct node g_n3 = { 3, 0 };
struct node g_n2 = { 2, &g_n3 };
struct node g_n1 = { 1, &g_n2 };
struct withfp g_fp = { add, noop, "ops" };
struct withfp g_fpnull = { 0, 0, 0 };
struct deep3 g_deep = { { { {1}, {2} }, {3} }, 4 };
struct chars g_chars = { 'x', -1, 200, "ab\n\"\\", { 0, 1, 0x7f, 0xff } };
int g_arr[5] = { 1, -2, 3, -4, 5 };
int g_zeros[40];
int g_rep[30] = { 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 3, 3, 3 };
int g_m23[2][3] = { {1, 2, 3}, {4, 5, 6} };
short g_m234[2][3][4] = { { {1, 2, 3, 4}, {5, 6, 7, 8} }, { {9} } };
char g_str[16] = "hello, world";
char g_full[5] = { 'a', 'b', 'c', 'd', 'e' };
char g_embedded[12] = "ab\0cd\0\0ef";
char g_esc[10] = "\t\x01\xff\"\\'?";
char g_names[3][8] = { "alpha", "beta", "" };
unsigned char g_ubytes[6] = { 0, 1, 2, 0xfe, 0xff, 'Z' };
wchar_t g_wstr[6] = L"wide";
char16_t g_u16str[5] = u"☺ok";
char32_t g_u32str[4] = U"x\U0001F600";
struct point g_points[3] = { {1, 2}, {3, 4}, {5, 6} };
struct point g_samepoints[12];
int *g_pint = &g_arr[2];
void *g_pvoid = &g_point;
const char *g_pstr = "a string literal";
char *g_pnull = 0;
int **g_ppint = &g_pint;
int (*g_fptr)(int, int) = add;
void (*g_fptrs[2])(void) = { noop, 0 };
int (*g_parr)[5] = &g_arr;
struct node *g_pnode = &g_n1;
const struct point *g_cpoint = &g_point;
char *g_dangling = (char *)16;
float g_farr[4] = { 0.5f, -1.25f, 1e10f, 3.0f };
double g_darr[3] = { 0.1, 0.2, 0.30000000000000004 };
bool g_bools[3] = { true, false, true };
enum color g_colors[3] = { RED, BLUE, GREEN };
struct flex *g_flex;
struct flex g_flexvar = { 2, { 7, 8 } };
_Float16 g_f16 = 1.5f16;
_Float16 g_f16tenth = 0.1f16;
struct zl { int n; int none[0]; };
struct zl g_zl = { 3 };
long double g_ldarr[2] = { 1.5L, -2.25L };

void marker(void) {}

int locals(int arg, const char *sarg) {
  int li = arg * 2;
  int vla[arg / 7];
  for (int i = 0; i < arg / 7; i++) vla[i] = i;
  char lc[8] = "loc";
  struct point lp = { 10, 20 };
  double ld = 1.0 / 3.0;
  int *lptr = &li;
  struct rect lr = { {5, 6}, {7, 8}, sarg };
  unsigned char lbuf[4] = { 1, 2, 3, 4 };
  enum flags lf = F_A | F_B | F_HI;
  marker();
  return li + lc[0] + lp.x + (int)ld + *lptr + lr.tl.x + lbuf[0] + lf + vla[0];
}

int main(void) {
  static char storage[sizeof(struct flex) + 4 * sizeof(int)];
  g_flex = (struct flex *)storage;
  g_flex->n = 4;
  for (int i = 0; i < 4; i++) g_flex->data[i] = i * i;
  return locals(21, "param string") > 0 ? 0 : 1;
}
