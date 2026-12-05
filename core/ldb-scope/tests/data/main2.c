#include <stdio.h>
#include "util.h"

int util_scale(int v, int k);

int main(int argc, char **argv)
{
  int a = twice_plus(argc, 3);
  int b = util_scale(a, argc);

  (void) argv;
  printf("%d %d\n", a, b);
  return 0;
}
