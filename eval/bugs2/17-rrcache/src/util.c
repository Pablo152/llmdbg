#include "util.h"

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

_Noreturn void die(const char *fmt, ...)
{
	va_list ap;

	fflush(stdout);
	fputs("rrcache: ", stderr);
	va_start(ap, fmt);
	vfprintf(stderr, fmt, ap);
	va_end(ap);
	fputc('\n', stderr);
	exit(2);
}

void warnx(const char *fmt, ...)
{
	va_list ap;

	fflush(stdout);
	fputs("rrcache: ", stderr);
	va_start(ap, fmt);
	vfprintf(stderr, fmt, ap);
	va_end(ap);
	fputc('\n', stderr);
}

void *xmalloc(size_t n)
{
	void *p = malloc(n ? n : 1);

	if (p == NULL)
		die("out of memory (%zu bytes)", n);
	return p;
}

void *xcalloc(size_t n, size_t size)
{
	void *p = calloc(n ? n : 1, size ? size : 1);

	if (p == NULL)
		die("out of memory (%zu x %zu bytes)", n, size);
	return p;
}

void *xrealloc(void *p, size_t n)
{
	void *q = realloc(p, n ? n : 1);

	if (q == NULL)
		die("out of memory (%zu bytes)", n);
	return q;
}

char *fmt_count(char *buf, size_t n, unsigned long v)
{
	char tmp[32];
	int len = snprintf(tmp, sizeof tmp, "%lu", v);
	size_t o = 0;

	for (int i = 0; i < len && o + 1 < n; i++) {
		if (i > 0 && (len - i) % 3 == 0 && o + 2 < n)
			buf[o++] = ',';
		buf[o++] = tmp[i];
	}
	buf[o] = '\0';
	return buf;
}

char *fmt_bytes(char *buf, size_t n, unsigned long v)
{
	if (v < 1024)
		snprintf(buf, n, "%lu B", v);
	else if (v < 1024UL * 1024)
		snprintf(buf, n, "%lu.%lu KiB", v / 1024, (v % 1024) * 10 / 1024);
	else
		snprintf(buf, n, "%lu.%lu MiB", v / (1024UL * 1024),
			 (v % (1024UL * 1024)) * 10 / (1024UL * 1024));
	return buf;
}

char *fmt_pct(char *buf, size_t n, unsigned long part, unsigned long whole)
{
	if (whole == 0) {
		snprintf(buf, n, "-");
		return buf;
	}
	/* one decimal, rounded half up, integer arithmetic only */
	unsigned long long t = ((unsigned long long)part * 2000 + whole) / (2ULL * whole);
	snprintf(buf, n, "%llu.%llu%%", t / 10, t % 10);
	return buf;
}

char *fmt_clock(char *buf, size_t n, uint64_t ms)
{
	uint64_t s = ms / 1000;

	snprintf(buf, n, "%02u:%02u:%02u.%03u", (unsigned)(s / 3600 % 100),
		 (unsigned)(s / 60 % 60), (unsigned)(s % 60), (unsigned)(ms % 1000));
	return buf;
}

uint32_t crc32c(uint32_t crc, const void *data, size_t len)
{
	const unsigned char *p = data;

	crc = ~crc;
	while (len--)
		crc = crc32c_table[(crc ^ *p++) & 0xff] ^ (crc >> 8);
	return ~crc;
}

int parse_u32(const char *s, uint32_t *out)
{
	uint64_t v = 0;

	if (*s == '\0')
		return -1;
	for (; *s; s++) {
		if (!ascii_isdigit(*s))
			return -1;
		v = v * 10 + (uint64_t)(*s - '0');
		if (v > UINT32_MAX)
			return -1;
	}
	*out = (uint32_t)v;
	return 0;
}

int parse_size(const char *s, size_t *out)
{
	uint64_t v = 0;
	const char *p = s;

	if (!ascii_isdigit(*p))
		return -1;
	for (; ascii_isdigit(*p); p++) {
		v = v * 10 + (uint64_t)(*p - '0');
		if (v > (1ULL << 40))
			return -1;
	}
	if (*p == 'k' || *p == 'K') {
		v *= 1024;
		p++;
	} else if (*p == 'm' || *p == 'M') {
		v *= 1024 * 1024;
		p++;
	}
	if (*p != '\0' || v == 0)
		return -1;
	*out = (size_t)v;
	return 0;
}
