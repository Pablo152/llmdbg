#pragma once
#include <stddef.h>
struct buf { char *data; size_t len, cap; };
int buf_reserve(struct buf *b, size_t n);
