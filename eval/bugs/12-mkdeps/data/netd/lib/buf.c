#include "buf.h"
#include <stdlib.h>

int buf_reserve(struct buf *b, size_t n)
{
    if (b->cap >= n)
        return 0;
    char *p = realloc(b->data, n);
    if (!p)
        return -1;
    b->data = p;
    b->cap = n;
    return 0;
}
