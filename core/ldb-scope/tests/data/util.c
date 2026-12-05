/* A second unit, so line queries see several line programs and a header
   function inlined in two units. */
#include "util.h"

int util_scale(int v, int k)
{
  int out = twice_plus(v, k);
  if (out > 1000) {
    int cut = out % 1000;
    out = cut;
  }
  return out;
}
