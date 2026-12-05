#ifndef BILLRUN_MONEY_H
#define BILLRUN_MONEY_H

#include <stddef.h>

/* Amounts on a bill are whole cents. */
typedef long long cents_t;

#define MONEY_BUFSZ 24

cents_t money_round(double dollars);
double money_dollars(cents_t c);
cents_t money_percent(cents_t base, double pct);
char *money_format(cents_t c, char *buf, size_t n);
char *money_format_plain(cents_t c, char *buf, size_t n);

#endif
