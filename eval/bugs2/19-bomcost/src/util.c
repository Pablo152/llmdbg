#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "util.h"

const char *progname = "bomcost";

void *xmalloc(size_t n)
{
	void *p = malloc(n ? n : 1);

	if (p == NULL)
		die("out of memory");
	return p;
}

void *xcalloc(size_t n, size_t size)
{
	void *p = calloc(n ? n : 1, size ? size : 1);

	if (p == NULL)
		die("out of memory");
	return p;
}

void *xrealloc(void *p, size_t n)
{
	p = realloc(p, n ? n : 1);
	if (p == NULL)
		die("out of memory");
	return p;
}

void die(const char *fmt, ...)
{
	va_list ap;

	fflush(stdout);
	fprintf(stderr, "%s: ", progname);
	va_start(ap, fmt);
	vfprintf(stderr, fmt, ap);
	va_end(ap);
	fputc('\n', stderr);
	exit(2);
}

void warn(const char *fmt, ...)
{
	va_list ap;

	fflush(stdout);
	fprintf(stderr, "%s: ", progname);
	va_start(ap, fmt);
	vfprintf(stderr, fmt, ap);
	va_end(ap);
	fputc('\n', stderr);
}

void field_str(char *dst, const char *src, size_t n)
{
	size_t len = 0;

	while (len < n && src[len] != 0)
		len++;
	memcpy(dst, src, len);
	dst[len] = 0;
}

void field_set(char *dst, size_t n, const char *src)
{
	size_t len = strlen(src);

	if (len > n)
		len = n;
	memcpy(dst, src, len);
	memset(dst + len, 0, n - len);
}

int field_eq(const char *field, size_t n, const char *s)
{
	size_t len = strlen(s);

	if (len > n || memcmp(field, s, len) != 0)
		return 0;
	return len == n || field[len] == 0;
}

const char *group_digits(char *buf, size_t n, long long v)
{
	char tmp[32];
	unsigned long long u = v < 0 ? 0ull - (unsigned long long)v : (unsigned long long)v;
	int len = 0, out = 0;

	do {
		if (len > 0 && len % 4 == 3)
			tmp[len++] = ',';
		tmp[len++] = (char)('0' + u % 10);
		u /= 10;
	} while (u != 0);
	if (v < 0)
		tmp[len++] = '-';
	if ((size_t)len >= n)
		len = (int)n - 1;
	while (len > 0)
		buf[out++] = tmp[--len];
	buf[out] = 0;
	return buf;
}
