#include "units.h"

#include <math.h>
#include <stdio.h>
#include <string.h>

void fmt_grouped(double v, int decimals, char *buf, size_t n)
{
    char raw[64], out[96];
    const char *dot;
    int neg = v < 0, len, i, o = 0, intlen;

    snprintf(raw, sizeof raw, "%.*f", decimals, fabs(v));
    dot = strchr(raw, '.');
    len = (int)strlen(raw);
    intlen = dot ? (int)(dot - raw) : len;
    if (neg)
        out[o++] = '-';
    for (i = 0; i < intlen; i++) {
        if (i > 0 && (intlen - i) % 3 == 0)
            out[o++] = ',';
        out[o++] = raw[i];
    }
    for (i = intlen; i < len; i++)
        out[o++] = raw[i];
    out[o] = '\0';
    snprintf(buf, n, "%s", out);
}

void fmt_area(double m2, enum area_unit u, char *buf, size_t n)
{
    char num[64];
    if (u == UNIT_HA || (u == UNIT_AUTO && m2 >= 10000.0)) {
        fmt_grouped(m2 / 10000.0, 4, num, sizeof num);
        snprintf(buf, n, "%s ha", num);
    } else {
        fmt_grouped(m2, 2, num, sizeof num);
        snprintf(buf, n, "%s m2", num);
    }
}

void fmt_length(double m, char *buf, size_t n)
{
    char num[64];
    if (m >= 10000.0) {
        fmt_grouped(m / 1000.0, 3, num, sizeof num);
        snprintf(buf, n, "%s km", num);
    } else {
        fmt_grouped(m, 1, num, sizeof num);
        snprintf(buf, n, "%s m", num);
    }
}

int parse_area_unit(const char *s, enum area_unit *u)
{
    if (strcmp(s, "auto") == 0)
        *u = UNIT_AUTO;
    else if (strcmp(s, "m2") == 0)
        *u = UNIT_M2;
    else if (strcmp(s, "ha") == 0)
        *u = UNIT_HA;
    else
        return -1;
    return 0;
}
