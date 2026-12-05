/* Test program for the ldb-cexpr oracle (tests/oracle.rs): globals and
 * locals of many shapes. gdb stops in `marker`, goes up to `walk` and
 * prints the expressions of tests/oracle.rs there. */
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct item {
    int key;
    struct item *next;
    char name[12];
    double weight;
} item_t;
struct point {
    int x, y;
};
struct rect {
    struct point lo, hi;
    const char *label;
};
union num {
    int i;
    float f;
    unsigned char b[4];
};
struct flags {
    unsigned ready : 1;
    unsigned mode : 3;
    int delta : 5;
    unsigned wide : 20;
};
struct anon {
    int tag;
    union {
        int iv;
        float fv;
    };
    struct {
        short a, b;
    };
};
enum color { RED, GREEN = 5, BLUE };
enum sign { NEG = -2, ZERO, POS };
typedef int (*binop)(int, int);
struct bucket {
    int count;
    int vals[4];
    struct item *head;
};
struct matrix {
    int rows, cols;
    int cells[3][4];
};

int g_counter = 42;
long g_big = -1234567890123L;
unsigned int g_mask = 0xf0f0f0f0u;
unsigned char g_bytes[8] = {1, 2, 3, 250, 255, 0, 7, 8};
short g_short = -300;
double g_ratio = 0.1;
float g_half = 0.5f;
long double g_ld = 3.25L;
char g_text[] = "hello, world";
const char *g_msg = "message";
int g_grid[2][3] = {{1, 2, 3}, {4, 5, 6}};
struct rect g_rect = {{1, 2}, {30, 40}, "box"};
struct item g_nodes[3];
struct item *g_head;
struct flags g_flags = {1, 5, -7, 123456};
struct anon g_anon;
union num g_num;
enum color g_color = BLUE;
enum sign g_sign = NEG;
binop g_op;
struct bucket g_bucket = {3, {10, 20, 30, 40}, 0};
struct matrix g_mat;
struct point *g_pts;
int *g_null = 0;
_Bool g_yes = 1;
uint64_t g_u64 = 18446744073709551615ULL;
int8_t g_i8 = -128;
double g_neg = -2.75;
unsigned long g_ul = 3000000000UL;
const int g_const = 17;
volatile int g_vol = -5;
item_t *g_items[2];

static int add(int a, int b) { return a + b; }

__attribute__((noinline)) void marker(void *a, void *b, void *c) {
    __asm__ volatile("" : : "r"(a), "r"(b), "r"(c) : "memory");
}

__attribute__((noinline)) int walk(struct item *it, int limit, struct rect *r) {
    int sum = 0;
    int i = 0;
    struct point local = {r->lo.x + 1, r->hi.y - 1};
    int arr[5] = {5, 4, 3, 2, 1};
    while (it && i < limit) {
        sum += it->key;
        it = it->next;
        i++;
    }
    marker(&local, arr, &sum);
    return sum + local.x + arr[2] + i;
}

int main(int argc, char **argv) {
    (void)argv;
    for (int i = 0; i < 3; i++) {
        g_nodes[i].key = (i + 1) * 11;
        g_nodes[i].next = i < 2 ? &g_nodes[i + 1] : 0;
        g_nodes[i].weight = 0.5 + i;
    }
    strcpy(g_nodes[0].name, "alpha");
    strcpy(g_nodes[1].name, "beta");
    strcpy(g_nodes[2].name, "gamma");
    g_head = &g_nodes[0];
    g_items[0] = &g_nodes[2];
    g_items[1] = 0;
    g_anon.tag = 9;
    g_anon.fv = 2.5f;
    g_anon.a = -3;
    g_anon.b = 4;
    g_num.f = 1.5f;
    g_op = add;
    g_bucket.head = &g_nodes[1];
    g_mat.rows = 3;
    g_mat.cols = 4;
    for (int r = 0; r < 3; r++)
        for (int c = 0; c < 4; c++) g_mat.cells[r][c] = r * 10 + c;
    g_pts = malloc(4 * sizeof *g_pts);
    for (int k = 0; k < 4; k++) {
        g_pts[k].x = k;
        g_pts[k].y = -k * 2;
    }
    return walk(g_head, 10 + argc, &g_rect) == 0;
}
