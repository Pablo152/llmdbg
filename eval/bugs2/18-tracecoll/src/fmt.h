/* fmt.h - buffered output and number formatting for the report */
#ifndef FMT_H
#define FMT_H

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

#define FMT_NUM	40	/* enough for any formatted number */

struct outbuf {
	FILE *f;
	char *buf;
	size_t len;
	size_t cap;
};

void out_init(struct outbuf *o, FILE *f);
void out_flush(struct outbuf *o);
void out_free(struct outbuf *o);

void out_putc(struct outbuf *o, char c);
void out_puts(struct outbuf *o, const char *s);
void out_printf(struct outbuf *o, const char *fmt, ...)
	__attribute__((format(printf, 2, 3)));

/* s padded to |width| columns: right-aligned if width > 0, left if < 0. */
void out_field(struct outbuf *o, const char *s, int width);
void out_spaces(struct outbuf *o, unsigned n);

/* Integers with thousands separators: 1,234,567. */
char *fmt_u64(char *buf, uint64_t v);
char *fmt_i64(char *buf, int64_t v);

/* Fixed point: v / 10^decimals with separators, e.g. 1,234.56. */
char *fmt_fixed(char *buf, int64_t v, unsigned decimals);

/* Byte counts: 512 B, 1.5 KiB, 23.4 MiB, 1.2 GiB. */
char *fmt_bytes(char *buf, uint64_t v);

/* num / den as a percentage with one decimal, e.g. 97.8%. */
char *fmt_pct(char *buf, uint64_t num, uint64_t den);

/* Simulated microseconds as seconds with one decimal. */
char *fmt_secs(char *buf, uint64_t usec);

#endif
