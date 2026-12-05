/* Test program for the ldb-scope oracle: inlining, lexical blocks,
   statics, varargs, recursion, loops. */
#include <stdarg.h>
#include <stdio.h>

struct point {
  int x, y;
};

static int counter;
int global_total;

static inline int sq(int v)
{
  int r = v * v;
  return r;
}

static inline int sum_sq(int a, int b)
{
  int s = sq(a) + sq(b);
  if (s > 100) {
    int big = s / 2;
    s = big + 1;
  }
  return s;
}

__attribute__((noinline)) int vsum(int n, ...)
{
  va_list ap;
  int total = 0;
  va_start(ap, n);
  for (int i = 0; i < n; i++) {
    int v = va_arg(ap, int);
    total += v;
  }
  va_end(ap);
  return total;
}

__attribute__((noinline)) int walk(struct point *p, int n)
{
  static int calls;
  int acc = 0;

  calls++;
  for (int i = 0; i < n; i++) {
    struct point q = p[i];
    if (q.x > q.y) {
      int d = q.x - q.y;
      acc += sum_sq(d, i);
    } else {
      int e = q.y - q.x;
      acc -= e;
    }
  }
  counter += calls;
  return acc;
}

__attribute__((noinline)) long fact(int n)
{
  if (n <= 1)
    return 1;
  return n * fact(n - 1);
}

int main(int argc, char **argv)
{
  struct point pts[4] = { { 5, 1 }, { 2, 7 }, { 9, 3 }, { argc, argc + 1 } };
  int r = walk(pts, 4);
  int s = sum_sq(argc, r);
  long f = fact(argc + 4);
  int t = vsum(3, r, s, (int) f);

  (void) argv;
  printf("%d %d %ld %d %d\n", r, s, f, t, counter);
  global_total = r + s + t;
  return global_total & 1;
}
