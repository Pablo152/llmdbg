#ifndef CSVFMT_MONEY_H
#define CSVFMT_MONEY_H

#include <stddef.h>

/* Decimal quantities are kept as integers in thousandths. */
int parse_milli(const char *s, long *out);
long mul_round_cents(long qty_milli, long price_milli);
long percent_of(long cents, int rate_bp);
void fmt_cents(long cents, char *buf, size_t n);
void fmt_milli(long milli, char *buf, size_t n);
void fmt_rate(int rate_bp, char *buf, size_t n);

#endif
