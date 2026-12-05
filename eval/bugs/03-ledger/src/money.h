#ifndef LEDGER_MONEY_H
#define LEDGER_MONEY_H

#include <stddef.h>

/* Amounts are kept in cents. */
struct numfmt {
    char decimal;   /* '.' or ',' */
    char group;     /* ',' '.' '\'' ' ' or 0 */
};

int money_parse(const char *s, const struct numfmt *nf, long *cents);
void money_format(long cents, const struct numfmt *nf, char *buf, size_t n);

#endif
