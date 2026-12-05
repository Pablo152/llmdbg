#ifndef LOGSTAT_UTIL_H
#define LOGSTAT_UTIL_H

#include <stddef.h>

void *xmalloc(size_t n);
void *xcalloc(size_t n, size_t size);
void *xrealloc(void *p, size_t n);
char *xstrdup(const char *s);
void die(const char *fmt, ...) __attribute__((noreturn, format(printf, 1, 2)));

#endif
