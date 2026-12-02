/* Test program for the ldb-expr oracles. Written to make GCC and Clang emit
 * many kinds of DWARF expressions at -O0 and -O2: register and stack
 * locations, location lists, entry values, pieces of structs and complex
 * numbers held in registers, implicit values and pointers, TLS, typed-stack
 * conversions, VLAs (bounds as expressions), and call-site values.
 *
 * Every tested local and parameter has a unique name so the end-to-end test
 * can find it in both gdb and the debug information. `marker` is the
 * breakpoint: each tested function calls it while its variables are live and
 * uses them afterwards. */

#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <complex.h>

#ifdef __clang__
#define NOINLINE __attribute__((noinline))
#else
#define NOINLINE __attribute__((noinline, noclone))
#endif
#define USED(x) __asm__ volatile("" : : "r"(x))

volatile int sink;
__thread int tls_counter = 3;
__thread long tls_array[4] = {1, 2, 3, 4};
static int static_table[16];

NOINLINE void marker(int id) { sink = id; __asm__ volatile("" ::: "memory"); }

struct pair { long a; long b; };
struct small { int x; short y; char z; };
struct mixed { double d; int i; };
struct bits { unsigned lo : 3; unsigned mid : 9; unsigned hi : 20; };

NOINLINE long t_ints(int ia, long ib, unsigned char ic, short id) {
    long t_sum = ia + ib;
    int t_prod = ia * id;
    unsigned t_mask = ic ^ 0x5a;
    marker(1);
    USED(t_sum); USED(t_prod); USED(t_mask);
    return t_sum + t_prod + t_mask + ia + ib + ic + id;
}

NOINLINE long t_pair(struct pair pp, struct small ps) {
    long p_first = pp.a * 3;
    long p_second = pp.b - ps.x;
    struct pair p_copy = pp;
    p_copy.a += ps.y;
    marker(2);
    USED(p_first); USED(p_second);
    return p_first + p_second + p_copy.a + p_copy.b + ps.z;
}

NOINLINE double t_float(double fa, float fb, int fi) {
    double f_mix = fa * fb + fi;
    float f_half = fb / 2;
    long f_trunc = (long)fa;
    marker(3);
    USED(f_trunc);
    return f_mix + f_half + f_trunc;
}

NOINLINE double t_mixed(struct mixed mx) {
    double m_d = mx.d + 1;
    int m_i = mx.i * 2;
    marker(4);
    return m_d + m_i;
}

static inline int helper_deref(const int *hp) { return *hp + 1; }

NOINLINE int t_implicit(int ia2) {
    int i_local = ia2 * 7;
    int *i_ptr = &i_local;
    int i_val = helper_deref(i_ptr);
    marker(5);
    return i_val + *i_ptr;
}

NOINLINE long t_vla(int vn) {
    long v_arr[vn];
    for (int v_i = 0; v_i < vn; v_i++)
        v_arr[v_i] = v_i * v_i;
    long v_total = 0;
    marker(6);
    for (int v_j = 0; v_j < vn; v_j++)
        v_total += v_arr[v_j];
    return v_total;
}

NOINLINE int t_tls(int tn) {
    int t_old = tls_counter;
    tls_counter += tn;
    tls_array[tn & 3] += t_old;
    marker(7);
    return tls_counter + t_old;
}

NOINLINE unsigned t_bits(struct bits bb) {
    unsigned b_lo = bb.lo;
    unsigned b_hi = bb.hi;
    marker(8);
    return b_lo + b_hi + bb.mid;
}

NOINLINE long t_loop(const long *la, int ln) {
    long l_acc = 0;
    long l_max = la[0];
    for (int l_k = 0; l_k < ln; l_k++) {
        l_acc += la[l_k];
        if (la[l_k] > l_max) l_max = la[l_k];
        if (l_k == ln / 2) marker(9);
    }
    return l_acc * 1000 + l_max;
}

NOINLINE double complex t_complex(double complex ca, double complex cb) {
    double complex c_prod = ca * cb;
    double c_abs = creal(c_prod) * cimag(c_prod);
    marker(10);
    return c_prod + c_abs;
}

NOINLINE __int128 t_wide(__int128 wa, unsigned long long wb) {
    __int128 w_prod = wa * (__int128)wb;
    unsigned long long w_hi = (unsigned long long)(w_prod >> 64);
    marker(11);
    USED(w_hi);
    return w_prod + w_hi;
}

NOINLINE int t_unused_param(int up_used, int up_unused, long up_more) {
    int u_r = up_used * 2;
    marker(12);
    return u_r + (int)up_more;
}

NOINLINE int t_static(int sx) {
    static int s_calls;
    s_calls++;
    static_table[sx & 15] += s_calls;
    marker(13);
    return static_table[sx & 15];
}

NOINLINE unsigned t_shifts(unsigned sa, int sb, unsigned long sc) {
    unsigned sh_l = sa << (sb & 31);
    int sh_r = sb >> 3;
    unsigned long sh_u = sc >> (sa & 63);
    unsigned char sh_byte = (unsigned char)(sa >> 5);
    long sh_signed = (long)(int)sa;
    marker(14);
    USED(sh_l); USED(sh_r); USED(sh_u); USED(sh_byte); USED(sh_signed);
    return sh_l + sh_r + (unsigned)sh_u + sh_byte + (unsigned)sh_signed;
}

NOINLINE int t_deep(int da, int db, int dc, int dd, int de, int df, int dg, int dh) {
    int d_sum = da + db + dc + dd + de + df + dg + dh;
    marker(15);
    return d_sum * da - dh;
}

int main(int argc, char **argv) {
    (void)argv;
    long r = 0;
    struct pair pp = {argc + 10, argc + 20};
    struct small ps = {argc + 1, (short)(argc + 2), (char)(argc + 3)};
    struct mixed mx = {argc + 0.5, argc + 4};
    struct bits bb = {5, 300, 70000};
    long arr[9] = {4, 8, 15, 16, 23, 42, 7, 3, 1};
    r += t_ints(argc + 4, argc * 100000000000L, (unsigned char)(argc + 200), (short)(argc - 30));
    r += t_pair(pp, ps);
    r += (long)t_float(argc + 1.25, argc + 2.5f, argc + 3);
    r += (long)t_mixed(mx);
    r += t_implicit(argc + 5);
    r += t_vla(argc + 6);
    r += t_tls(argc + 1);
    r += t_bits(bb);
    r += t_loop(arr, 9);
    r += (long)creal(t_complex(argc + 1.0 + 2.0 * I, argc + 3.0 - 1.0 * I));
    r += (long)t_wide(((__int128)argc << 70) + 12345, 0x123456789abcdefULL + argc);
    r += t_unused_param(argc + 7, argc + 8, argc + 9);
    r += t_static(argc + 2);
    r += t_shifts(0xdeadbeefu + argc, -100 - argc, 0xfedcba9876543210UL + argc);
    r += t_deep(argc, argc + 1, argc + 2, argc + 3, argc + 4, argc + 5, argc + 6, argc + 7);
    return (int)(r & 1);
}
