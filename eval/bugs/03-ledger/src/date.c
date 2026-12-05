#include "date.h"

#include <ctype.h>
#include <stdio.h>
#include <string.h>

static const char *const month_abbr[12] = {
    "jan", "feb", "mar", "apr", "may", "jun",
    "jul", "aug", "sep", "oct", "nov", "dec",
};

static const char *const month_full[12] = {
    "January", "February", "March", "April", "May", "June",
    "July", "August", "September", "October", "November", "December",
};

static int is_leap(int y)
{
    return (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
}

static int days_in_month(int y, int m)
{
    static const unsigned char dim[12] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};
    if (m == 2 && is_leap(y))
        return 29;
    return dim[m - 1];
}

int date_ok(struct date d)
{
    if (d.y < 1900 || d.y > 2199)
        return 0;
    if (d.m < 1 || d.m > 12)
        return 0;
    return d.d >= 1 && d.d <= days_in_month(d.y, d.m);
}

/* Reads up to maxdig decimal digits; returns the position after them or NULL. */
static const char *read_num(const char *s, int maxdig, int *out)
{
    int v = 0, n = 0;
    while (n < maxdig && isdigit((unsigned char)s[n])) {
        v = v * 10 + (s[n] - '0');
        n++;
    }
    if (n == 0)
        return NULL;
    *out = v;
    return s + n;
}

static int is_sep(char c)
{
    return c == '-' || c == '.' || c == '/';
}

static int month_from_name(const char *s, const char **end)
{
    char buf[4];
    int i;

    for (i = 0; i < 3; i++) {
        if (!isalpha((unsigned char)s[i]))
            return 0;
        buf[i] = (char)tolower((unsigned char)s[i]);
    }
    buf[3] = '\0';
    for (i = 0; i < 12; i++) {
        if (strcmp(buf, month_abbr[i]) == 0) {
            s += 3;
            while (isalpha((unsigned char)*s))
                s++;
            *end = s;
            return i + 1;
        }
    }
    return 0;
}

static struct date make_date(int y, int m, int d)
{
    struct date r;
    if (y < 100)
        y += 2000;
    r.y = (short)y;
    r.m = (unsigned char)m;
    r.d = (unsigned char)d;
    return r;
}

struct date date_parse(const char *s, enum date_style style)
{
    static const struct date none = {0, 0, 0};
    int a, b, c;
    const char *p = s;

    while (*p == ' ')
        p++;

    if (style == DATE_TEXT) {
        const char *q;
        int m;
        if (!(p = read_num(p, 2, &a)))
            return none;
        while (*p == ' ')
            p++;
        if (!(m = month_from_name(p, &q)))
            return none;
        while (*q == ' ' || *q == ',')
            q++;
        if (!(q = read_num(q, 4, &c)))
            return none;
        return make_date(c, m, a);
    }

    if (!(p = read_num(p, 4, &a)) || !is_sep(*p))
        return none;
    p++;
    if (!(p = read_num(p, 2, &b)) || !is_sep(*p))
        return none;
    p++;
    if (!(p = read_num(p, 4, &c)))
        return none;
    while (*p == ' ')
        p++;
    if (*p != '\0')
        return none;

    switch (style) {
    case DATE_ISO:
        return make_date(a, b, c);
    case DATE_DMY:
        return make_date(c, b, a);
    case DATE_MDY:
        return make_date(c, a, b);
    default:
        return none;
    }
}

/* Days since 1970-01-01 (proleptic Gregorian). */
long date_serial(struct date d)
{
    long y = d.y;
    unsigned m = d.m, dd = d.d;
    long era;
    unsigned yoe, doy, doe;

    y -= m <= 2;
    era = (y >= 0 ? y : y - 399) / 400;
    yoe = (unsigned)(y - era * 400);
    doy = (153 * (m + (m > 2 ? -3 : 9)) + 2) / 5 + dd - 1;
    doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    return era * 146097 + (long)doe - 719468;
}

int date_month_key(struct date d)
{
    return d.y * 100 + d.m;
}

int date_cmp(struct date a, struct date b)
{
    long sa = date_serial(a), sb = date_serial(b);
    return (sa > sb) - (sa < sb);
}

void date_format(struct date d, char *buf, size_t n)
{
    snprintf(buf, n, "%04d-%02d-%02d", d.y, d.m, d.d);
}

int month_key_parse(const char *s, int *key)
{
    int y, m;
    const char *p = read_num(s, 4, &y);
    if (!p || *p != '-')
        return -1;
    p = read_num(p + 1, 2, &m);
    if (!p || *p != '\0' || m < 1 || m > 12 || y < 1900)
        return -1;
    *key = y * 100 + m;
    return 0;
}

struct date month_first_day(int key)
{
    return make_date(key / 100, key % 100, 1);
}

struct date month_next(int key)
{
    int y = key / 100, m = key % 100;
    if (++m > 12) {
        m = 1;
        y++;
    }
    return make_date(y, m, 1);
}

const char *month_name(int m)
{
    if (m < 1 || m > 12)
        return "?";
    return month_full[m - 1];
}
