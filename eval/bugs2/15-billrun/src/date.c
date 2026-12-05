#include "date.h"

#include <stdio.h>

int date_is_leap(int y)
{
    return (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
}

int date_month_days(int y, int m)
{
    static const int mdays[12] = { 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31 };

    if (m < 1 || m > 12)
        return 0;
    return mdays[m - 1] + (m == 2 && date_is_leap(y));
}

int date_valid_ymd(int y, int m, int d)
{
    return y >= 1900 && y <= 2199 && m >= 1 && m <= 12 &&
           d >= 1 && d <= date_month_days(y, m);
}

/*
 * Civil date to day number and back, after H. Hinnant, "chrono-Compatible
 * Low-Level Date Algorithms".  Valid for the whole range of int years we use.
 */
int date_from_ymd(int y, int m, int d)
{
    int era, yoe, doy, doe;

    y -= m <= 2;
    era = (y >= 0 ? y : y - 399) / 400;
    yoe = y - era * 400;
    doy = (153 * (m > 2 ? m - 3 : m + 9) + 2) / 5 + d - 1;
    doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    return era * 146097 + doe - 719468;
}

void date_to_ymd(int day, int *y, int *m, int *d)
{
    int z = day + 719468;
    int era = (z >= 0 ? z : z - 146096) / 146097;
    int doe = z - era * 146097;
    int yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    int doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    int mp = (5 * doy + 2) / 153;

    *d = doy - (153 * mp + 2) / 5 + 1;
    *m = mp < 10 ? mp + 3 : mp - 9;
    *y = yoe + era * 400 + (*m <= 2);
}

static int digits(const char *s, int n, int *out)
{
    int v = 0, i;

    for (i = 0; i < n; i++) {
        if (s[i] < '0' || s[i] > '9')
            return -1;
        v = v * 10 + (s[i] - '0');
    }
    *out = v;
    return 0;
}

/* Strict YYYY-MM-DD. */
int date_parse(const char *s, int *day)
{
    int y, m, d;

    if (digits(s, 4, &y) < 0 || s[4] != '-' || digits(s + 5, 2, &m) < 0 ||
        s[7] != '-' || digits(s + 8, 2, &d) < 0 || s[10] != '\0')
        return -1;
    if (!date_valid_ymd(y, m, d))
        return -1;
    *day = date_from_ymd(y, m, d);
    return 0;
}

/* YYYY-MM, as used for billing cycles. */
int date_parse_month(const char *s, int *y, int *m)
{
    if (digits(s, 4, y) < 0 || s[4] != '-' || digits(s + 5, 2, m) < 0 || s[7] != '\0')
        return -1;
    if (!date_valid_ymd(*y, *m, 1))
        return -1;
    return 0;
}

char *date_format(int day, char *buf)
{
    int y, m, d;

    date_to_ymd(day, &y, &m, &d);
    snprintf(buf, DATE_BUFSZ, "%04d-%02d-%02d", y, m, d);
    return buf;
}

/* 0 = Monday ... 6 = Sunday.  1970-01-01 was a Thursday. */
int date_weekday(int day)
{
    int w = (day + 3) % 7;

    return w < 0 ? w + 7 : w;
}

/* Month (1-12) of a day number. */
int date_month(int day)
{
    int y, m, d;

    date_to_ymd(day, &y, &m, &d);
    return m;
}

/* Day d of the given month, clamped to the length of the month. */
int date_in_month(int y, int m, int d)
{
    int n = date_month_days(y, m);

    if (d > n)
        d = n;
    if (d < 1)
        d = 1;
    return date_from_ymd(y, m, d);
}

void date_month_step(int *y, int *m, int k)
{
    int idx = *y * 12 + (*m - 1) + k;

    *y = idx / 12;
    *m = idx % 12 + 1;
}

/* Number of days [a_from, a_to) and [b_from, b_to) have in common. */
int date_overlap(int a_from, int a_to, int b_from, int b_to)
{
    int lo = a_from > b_from ? a_from : b_from;
    int hi = a_to < b_to ? a_to : b_to;

    return hi > lo ? hi - lo : 0;
}
