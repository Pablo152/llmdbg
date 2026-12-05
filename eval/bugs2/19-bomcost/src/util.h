/*
 * Small helpers used everywhere.
 */
#ifndef UTIL_H
#define UTIL_H

#include <stddef.h>

extern const char *progname;

void *xmalloc(size_t n);
void *xcalloc(size_t n, size_t size);
void *xrealloc(void *p, size_t n);
void die(const char *fmt, ...) __attribute__((format(printf, 1, 2), noreturn));
void warn(const char *fmt, ...) __attribute__((format(printf, 1, 2)));

/* Copies a fixed-width, NUL-padded field into a C string of size n + 1. */
void field_str(char *dst, const char *src, size_t n);

/* Fills a fixed-width field from a C string, NUL-padding it. */
void field_set(char *dst, size_t n, const char *src);

/* Compares a fixed-width field with a C string. */
int field_eq(const char *field, size_t n, const char *s);

/* Formats an integer with thousands separators. */
const char *group_digits(char *buf, size_t n, long long v);

#endif
