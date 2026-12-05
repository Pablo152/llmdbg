/*
 * util.c - memory, messages and small string helpers.
 */
#include <math.h>
#include <stdlib.h>
#include <string.h>

#include "util.h"

const char *progname = "rxqc";
int verbose;

void *xmalloc(size_t n)
{
	void *p = malloc(n ? n : 1);

	if (!p)
		die("out of memory (%zu bytes)", n);
	return p;
}

void *xcalloc(size_t n, size_t size)
{
	void *p = calloc(n ? n : 1, size ? size : 1);

	if (!p)
		die("out of memory (%zu x %zu bytes)", n, size);
	return p;
}

void *xrealloc(void *p, size_t n)
{
	void *q = realloc(p, n ? n : 1);

	if (!q)
		die("out of memory (%zu bytes)", n);
	return q;
}

char *xstrdup(const char *s)
{
	size_t n = strlen(s) + 1;
	char *d = xmalloc(n);

	memcpy(d, s, n);
	return d;
}

static void vmsg(const char *prefix, const char *fmt, va_list ap)
{
	fflush(stdout);
	fprintf(stderr, "%s: %s", progname, prefix);
	vfprintf(stderr, fmt, ap);
	fputc('\n', stderr);
}

void die(const char *fmt, ...)
{
	va_list ap;

	va_start(ap, fmt);
	vmsg("", fmt, ap);
	va_end(ap);
	exit(2);
}

void warnx(const char *fmt, ...)
{
	va_list ap;

	va_start(ap, fmt);
	vmsg("warning: ", fmt, ap);
	va_end(ap);
}

void note(const char *fmt, ...)
{
	va_list ap;

	if (!verbose)
		return;
	va_start(ap, fmt);
	vmsg("", fmt, ap);
	va_end(ap);
}

void field_str(char *dst, size_t dstlen, const char *src, size_t srclen)
{
	size_t n = 0;

	if (dstlen == 0)
		return;
	while (n < srclen && n + 1 < dstlen && src[n] != '\0') {
		char c = src[n];

		dst[n] = (c >= 0x20 && c < 0x7f) ? c : '?';
		n++;
	}
	while (n > 0 && dst[n - 1] == ' ')
		n--;
	dst[n] = '\0';
}

const char *basename_of(const char *path)
{
	const char *s = strrchr(path, '/');

	return s ? s + 1 : path;
}

void rs_init(struct runstat *rs)
{
	rs->n = 0;
	rs->mean = 0.0;
	rs->m2 = 0.0;
	rs->min = HUGE_VAL;
	rs->max = -HUGE_VAL;
}

void rs_add(struct runstat *rs, double x)
{
	double d;

	rs->n++;
	d = x - rs->mean;
	rs->mean += d / (double)rs->n;
	rs->m2 += d * (x - rs->mean);
	if (x < rs->min)
		rs->min = x;
	if (x > rs->max)
		rs->max = x;
}

double rs_sd(const struct runstat *rs)
{
	if (rs->n < 2)
		return 0.0;
	return sqrt(rs->m2 / (double)(rs->n - 1));
}

void rs_merge(struct runstat *dst, const struct runstat *src)
{
	double n, d;

	if (src->n == 0)
		return;
	if (dst->n == 0) {
		*dst = *src;
		return;
	}
	n = (double)(dst->n + src->n);
	d = src->mean - dst->mean;
	dst->m2 += src->m2 + d * d * (double)dst->n * (double)src->n / n;
	dst->mean += d * (double)src->n / n;
	dst->n += src->n;
	if (src->min < dst->min)
		dst->min = src->min;
	if (src->max > dst->max)
		dst->max = src->max;
}

void vec_init(struct vec *v, size_t size)
{
	v->v = NULL;
	v->n = 0;
	v->cap = 0;
	v->size = size;
}

void *vec_push(struct vec *v)
{
	void *p;

	if (v->n == v->cap) {
		v->cap = v->cap ? v->cap * 2 : 16;
		v->v = xrealloc(v->v, v->cap * v->size);
	}
	p = (char *)v->v + v->n * v->size;
	memset(p, 0, v->size);
	v->n++;
	return p;
}

void *vec_at(const struct vec *v, size_t i)
{
	return (char *)v->v + i * v->size;
}

void vec_free(struct vec *v)
{
	free(v->v);
	vec_init(v, v->size);
}
