#ifndef KVSIM_UTIL_H
#define KVSIM_UTIL_H

#include <stddef.h>
#include <stdint.h>

void *xmalloc(size_t n);
void *xcalloc(size_t n, size_t size);
void *xrealloc(void *p, size_t n);
char *xmemdup(const void *p, size_t n);
void die(const char *fmt, ...) __attribute__((noreturn, format(printf, 1, 2)));

uint32_t hash_bytes(const char *p, size_t n);
int parse_u64(const char *s, uint64_t *out);
int parse_i64(const char *s, int64_t *out);

#endif
