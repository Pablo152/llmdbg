/* fmt.c - buffered output and number formatting for the report */
#include "fmt.h"

#include <stdarg.h>
#include <stdlib.h>
#include <string.h>

#include "util.h"

void out_init(struct outbuf *o, FILE *f)
{
	o->f = f;
	o->cap = 8192;
	o->len = 0;
	o->buf = xmalloc(o->cap);
}

void out_flush(struct outbuf *o)
{
	if (o->len > 0 && fwrite(o->buf, 1, o->len, o->f) != o->len)
		die("write error");
	o->len = 0;
	fflush(o->f);
}

void out_free(struct outbuf *o)
{
	out_flush(o);
	free(o->buf);
	o->buf = NULL;
}

static void reserve(struct outbuf *o, size_t n)
{
	if (o->len + n <= o->cap)
		return;
	out_flush(o);
	if (n > o->cap) {
		o->cap = n;
		o->buf = xrealloc(o->buf, o->cap);
	}
}

void out_putc(struct outbuf *o, char c)
{
	reserve(o, 1);
	o->buf[o->len++] = c;
}

void out_puts(struct outbuf *o, const char *s)
{
	size_t n = strlen(s);

	reserve(o, n);
	memcpy(o->buf + o->len, s, n);
	o->len += n;
}

void out_printf(struct outbuf *o, const char *fmt, ...)
{
	va_list ap;
	int n;

	va_start(ap, fmt);
	n = vsnprintf(NULL, 0, fmt, ap);
	va_end(ap);
	if (n < 0)
		die("format error");
	reserve(o, (size_t)n + 1);
	va_start(ap, fmt);
	vsnprintf(o->buf + o->len, (size_t)n + 1, fmt, ap);
	va_end(ap);
	o->len += (size_t)n;
}

void out_spaces(struct outbuf *o, unsigned n)
{
	reserve(o, n);
	memset(o->buf + o->len, ' ', n);
	o->len += n;
}

void out_field(struct outbuf *o, const char *s, int width)
{
	size_t n = strlen(s);
	unsigned w = (unsigned)(width < 0 ? -width : width);
	unsigned pad = n < w ? w - (unsigned)n : 0;

	if (width > 0)
		out_spaces(o, pad);
	out_puts(o, s);
	if (width < 0)
		out_spaces(o, pad);
}

/* Digits of v with a separator every three, into buf; returns buf. */
static char *group_digits(char *buf, uint64_t v, int negative)
{
	char tmp[FMT_NUM];
	int n = 0, k = 0, i;

	do {
		if (k == 3) {
			tmp[n++] = ',';
			k = 0;
		}
		tmp[n++] = (char)('0' + v % 10);
		v /= 10;
		k++;
	} while (v != 0);
	i = 0;
	if (negative)
		buf[i++] = '-';
	while (n > 0)
		buf[i++] = tmp[--n];
	buf[i] = '\0';
	return buf;
}

char *fmt_u64(char *buf, uint64_t v)
{
	return group_digits(buf, v, 0);
}

char *fmt_i64(char *buf, int64_t v)
{
	if (v < 0)
		return group_digits(buf, (uint64_t)0 - (uint64_t)v, 1);
	return group_digits(buf, (uint64_t)v, 0);
}

char *fmt_fixed(char *buf, int64_t v, unsigned decimals)
{
	uint64_t scale = 1, mag, frac;
	size_t n;
	unsigned i;

	for (i = 0; i < decimals; i++)
		scale *= 10;
	mag = v < 0 ? (uint64_t)0 - (uint64_t)v : (uint64_t)v;
	group_digits(buf, mag / scale, v < 0 && mag != 0);
	if (decimals == 0)
		return buf;
	frac = mag % scale;
	n = strlen(buf);
	buf[n++] = '.';
	for (i = decimals; i > 0; i--) {
		buf[n + i - 1] = (char)('0' + frac % 10);
		frac /= 10;
	}
	buf[n + decimals] = '\0';
	return buf;
}

char *fmt_bytes(char *buf, uint64_t v)
{
	static const char *const units[] = { "KiB", "MiB", "GiB", "TiB" };
	uint64_t scale = 1024;
	unsigned u = 0;

	if (v < 1024) {
		snprintf(buf, FMT_NUM, "%u B", (unsigned)v);
		return buf;
	}
	while (u + 1 < ARRAY_LEN(units) && v >= scale * 1024) {
		scale *= 1024;
		u++;
	}
	/* One decimal, rounded half up. */
	fmt_fixed(buf, (int64_t)((v * 10 + scale / 2) / scale), 1);
	strcat(buf, " ");
	strcat(buf, units[u]);
	return buf;
}

char *fmt_pct(char *buf, uint64_t num, uint64_t den)
{
	if (den == 0) {
		strcpy(buf, "-");
		return buf;
	}
	fmt_fixed(buf, (int64_t)((num * 1000 + den / 2) / den), 1);
	strcat(buf, "%");
	return buf;
}

char *fmt_secs(char *buf, uint64_t usec)
{
	fmt_fixed(buf, (int64_t)((usec + 50000) / 100000), 1);
	strcat(buf, " s");
	return buf;
}
