/* Test program for the ldb-dwarf oracle test: many kinds of entries. */
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum color { RED = -1, GREEN = 7, BLUE = 300 };
typedef struct node { struct node *next; long value; unsigned flag : 3; signed small : 5; } node_t;
union u { int i; float f; char c[6]; };
static __thread int tls_counter;
volatile const int vci = 5;
const char *names[] = { "alpha", "beta", "gamma\"quote" };
static double table[3][4];
int (*fnptr)(int, ...);

static inline int sq(int x) { return x * x; }

static int vsum(int n, ...) {
  va_list ap; va_start(ap, n);
  int s = 0;
  for (int i = 0; i < n; i++) s += va_arg(ap, int);
  va_end(ap);
  return s;
}

__attribute__((noinline)) static long walk(node_t *n, enum color c) {
  long t = 0;
  while (n) { t += n->value * sq((int)c) + n->flag; n = n->next; }
  return t;
}

int main(int argc, char **argv) {
  static int calls;
  node_t nodes[4];
  union u uu; uu.i = argc;
  for (int i = 0; i < 4; i++) { nodes[i].next = i < 3 ? &nodes[i + 1] : NULL; nodes[i].value = atoi(argc > i ? argv[i] : "1"); nodes[i].flag = i; nodes[i].small = -i; }
  long r = walk(nodes, argc > 2 ? BLUE : GREEN);
  char buf[64];
  if (argc > 1) { size_t len = strlen(argv[1]); memcpy(buf, argv[1], len < 63 ? len : 63); buf[63] = 0; puts(buf); }
  tls_counter += calls++;
  table[argc % 3][1] = r;
  fnptr = (int (*)(int, ...))vsum;
  printf("%ld %d %s %f %d\n", r, vsum(3, 1, 2, argc), names[argc % 3], table[0][1], uu.c[0] + vci + tls_counter);
  return (int)r & 0x7f;
}
