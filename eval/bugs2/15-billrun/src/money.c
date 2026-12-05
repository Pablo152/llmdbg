#include "money.h"

#include <math.h>
#include <stdio.h>
#include <string.h>

/*
 * Round a dollar amount to cents, halves away from zero.  The small bias
 * keeps amounts such as 2.675 (stored as 2.67499999...) rounding the way a
 * person working on paper would round them.
 */
cents_t money_round(double dollars)
{
    double c = dollars * 100.0;

    if (c >= 0)
        return (cents_t)floor(c + 0.5 + 1e-7);
    return -(cents_t)floor(-c + 0.5 + 1e-7);
}

double money_dollars(cents_t c)
{
    return (double)c / 100.0;
}

/* pct percent of an amount that is already in cents. */
cents_t money_percent(cents_t base, double pct)
{
    return money_round((double)base * pct / 10000.0);
}

/* 1234567 -> "12,345.67", -5 -> "-0.05". */
char *money_format(cents_t c, char *buf, size_t n)
{
    char digits[32];
    char tmp[MONEY_BUFSZ + 8];
    unsigned long long v = c < 0 ? (unsigned long long)(-(c + 1)) + 1 : (unsigned long long)c;
    int len, i, k = 0, lead;

    snprintf(digits, sizeof digits, "%llu", v / 100);
    len = (int)strlen(digits);
    if (c < 0)
        tmp[k++] = '-';
    lead = len % 3 == 0 ? 3 : len % 3;
    for (i = 0; i < len; i++) {
        if (i > 0 && (i - lead) % 3 == 0)
            tmp[k++] = ',';
        tmp[k++] = digits[i];
    }
    snprintf(tmp + k, sizeof tmp - (size_t)k, ".%02llu", v % 100);
    snprintf(buf, n, "%s", tmp);
    return buf;
}

/* Without thousands separators, for the machine-readable totals. */
char *money_format_plain(cents_t c, char *buf, size_t n)
{
    unsigned long long v = c < 0 ? (unsigned long long)(-(c + 1)) + 1 : (unsigned long long)c;

    snprintf(buf, n, "%s%llu.%02llu", c < 0 ? "-" : "", v / 100, v % 100);
    return buf;
}
