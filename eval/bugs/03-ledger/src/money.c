#include "money.h"

#include <ctype.h>
#include <stdio.h>
#include <string.h>

static int skip_currency(const char **ps)
{
    const char *s = *ps;
    /* Some exports prefix the symbol ("EUR 12,30", "$12.30", "€ 12,30"). */
    if (strncmp(s, "\xe2\x82\xac", 3) == 0) {
        s += 3;
    } else if (*s == '$') {
        s++;
    } else if (isupper((unsigned char)s[0]) && isupper((unsigned char)s[1]) &&
               isupper((unsigned char)s[2])) {
        s += 3;
    } else {
        return 0;
    }
    while (*s == ' ')
        s++;
    *ps = s;
    return 1;
}

int money_parse(const char *s, const struct numfmt *nf, long *cents)
{
    long whole = 0, frac = 0;
    int neg = 0, fdig = 0, digits = 0;
    const char *p = s;

    while (*p == ' ')
        p++;
    if (*p == '(') {
        neg = 1;
        p++;
    }
    if (*p == '-') {
        neg = !neg;
        p++;
    } else if (*p == '+') {
        p++;
    }
    skip_currency(&p);

    for (; *p; p++) {
        if (isdigit((unsigned char)*p)) {
            if (whole > 9999999999L)
                return -1;
            whole = whole * 10 + (*p - '0');
            digits++;
        } else if (nf->group && *p == nf->group) {
            continue;
        } else {
            break;
        }
    }
    if (*p == nf->decimal) {
        p++;
        while (isdigit((unsigned char)*p)) {
            if (fdig < 2) {
                frac = frac * 10 + (*p - '0');
                fdig++;
            }
            p++;
            digits++;
        }
    }
    if (digits == 0)
        return -1;
    while (fdig < 2) {
        frac *= 10;
        fdig++;
    }
    if (*p == ')') {
        if (!neg)
            return -1;
        p++;
    } else if (*p == '-') {
        neg = !neg;
        p++;
    }
    while (*p == ' ')
        p++;
    if (*p != '\0' && !skip_currency(&p))
        return -1;
    if (*p != '\0')
        return -1;

    *cents = whole * 100 + frac;
    if (neg)
        *cents = -*cents;
    return 0;
}

void money_format(long cents, const struct numfmt *nf, char *buf, size_t n)
{
    char digits[32], out[48];
    unsigned long v = cents < 0 ? (unsigned long)-cents : (unsigned long)cents;
    unsigned long whole = v / 100;
    int len, i, o = 0;

    len = snprintf(digits, sizeof digits, "%lu", whole);
    if (cents < 0)
        out[o++] = '-';
    for (i = 0; i < len; i++) {
        if (i > 0 && nf->group && (len - i) % 3 == 0)
            out[o++] = nf->group;
        out[o++] = digits[i];
    }
    out[o++] = nf->decimal;
    out[o++] = (char)('0' + (v % 100) / 10);
    out[o++] = (char)('0' + v % 10);
    out[o] = '\0';
    snprintf(buf, n, "%s", out);
}
