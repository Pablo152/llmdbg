#include "money.h"

#include <ctype.h>
#include <stdio.h>
#include <string.h>

int parse_milli(const char *s, long *out)
{
    long whole = 0, frac = 0;
    int neg = 0, fd = 0, nd = 0;

    while (*s == ' ')
        s++;
    if (*s == '-') {
        neg = 1;
        s++;
    }
    for (; *s; s++) {
        if (isdigit((unsigned char)*s)) {
            whole = whole * 10 + (*s - '0');
            nd++;
            if (whole > 999999999L)
                return -1;
        } else if (*s == ' ' || (unsigned char)*s == 0xa0) {
            continue;
        } else {
            break;
        }
    }
    if (*s == ',' || *s == '.') {
        s++;
        for (; isdigit((unsigned char)*s); s++) {
            if (fd < 3) {
                frac = frac * 10 + (*s - '0');
                fd++;
            }
            nd++;
        }
    }
    while (*s == ' ')
        s++;
    if (*s != '\0' || nd == 0)
        return -1;
    while (fd < 3) {
        frac *= 10;
        fd++;
    }
    *out = whole * 1000 + frac;
    if (neg)
        *out = -*out;
    return 0;
}

/* qty and price in thousandths; result in cents, rounded half away from zero. */
long mul_round_cents(long qty_milli, long price_milli)
{
    long p = qty_milli * price_milli;   /* millionths of a unit */
    long half = 5000;
    if (p < 0)
        return -((-p + half) / 10000);
    return (p + half) / 10000;
}

/* rate in basis points (2000 = 20 %) */
long percent_of(long cents, int rate_bp)
{
    long p = cents * rate_bp;
    if (p < 0)
        return -((-p + 5000) / 10000);
    return (p + 5000) / 10000;
}

static void group(const char *digits, char *out, size_t n)
{
    size_t len = strlen(digits), i, o = 0;
    for (i = 0; i < len && o + 2 < n; i++) {
        if (i > 0 && (len - i) % 3 == 0)
            out[o++] = ' ';
        out[o++] = digits[i];
    }
    out[o] = '\0';
}

void fmt_cents(long cents, char *buf, size_t n)
{
    char d[24], g[32];
    unsigned long v = cents < 0 ? (unsigned long)-cents : (unsigned long)cents;
    snprintf(d, sizeof d, "%lu", v / 100);
    group(d, g, sizeof g);
    snprintf(buf, n, "%s%s,%02lu", cents < 0 ? "-" : "", g, v % 100);
}

void fmt_milli(long milli, char *buf, size_t n)
{
    unsigned long v = milli < 0 ? (unsigned long)-milli : (unsigned long)milli;
    const char *sign = milli < 0 ? "-" : "";
    if (v % 1000 == 0)
        snprintf(buf, n, "%s%lu", sign, v / 1000);
    else if (v % 100 == 0)
        snprintf(buf, n, "%s%lu,%lu", sign, v / 1000, (v % 1000) / 100);
    else if (v % 10 == 0)
        snprintf(buf, n, "%s%lu,%02lu", sign, v / 1000, (v % 1000) / 10);
    else
        snprintf(buf, n, "%s%lu,%03lu", sign, v / 1000, v % 1000);
}

void fmt_rate(int rate_bp, char *buf, size_t n)
{
    if (rate_bp % 100 == 0)
        snprintf(buf, n, "%d %%", rate_bp / 100);
    else if (rate_bp % 10 == 0)
        snprintf(buf, n, "%d,%d %%", rate_bp / 100, (rate_bp % 100) / 10);
    else
        snprintf(buf, n, "%d,%02d %%", rate_bp / 100, rate_bp % 100);
}
