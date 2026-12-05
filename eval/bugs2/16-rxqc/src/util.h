/*
 * util.h - memory, messages and small string helpers.
 */
#ifndef RXQC_UTIL_H
#define RXQC_UTIL_H

#include <stdarg.h>
#include <stdio.h>

#include "types.h"

extern const char *progname;
extern int verbose;

void *xmalloc(size_t n);
void *xcalloc(size_t n, size_t size);
void *xrealloc(void *p, size_t n);
char *xstrdup(const char *s);

void die(const char *fmt, ...) __attribute__((format(printf, 1, 2), noreturn));
void warnx(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
void note(const char *fmt, ...) __attribute__((format(printf, 1, 2)));

/* Copy a fixed-size, possibly unterminated field and strip trailing blanks. */
void field_str(char *dst, size_t dstlen, const char *src, size_t srclen);
const char *basename_of(const char *path);

/* Running mean / variance / extremes (Welford) */
struct runstat {
	u64 n;
	double mean, m2;
	double min, max;
};

void rs_init(struct runstat *rs);
void rs_add(struct runstat *rs, double x);
double rs_sd(const struct runstat *rs);
void rs_merge(struct runstat *dst, const struct runstat *src);

/* Growing array of fixed-size elements */
struct vec {
	void *v;
	size_t n, cap, size;
};

void vec_init(struct vec *v, size_t size);
void *vec_push(struct vec *v);
void *vec_at(const struct vec *v, size_t i);
void vec_free(struct vec *v);

#endif
