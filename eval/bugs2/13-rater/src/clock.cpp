#include "clock.h"
#include "../lib/caltime.h"

#include <cstdio>

namespace {

bool digits(const std::string &s, size_t pos, size_t n, int *out)
{
    if (pos + n > s.size())
        return false;
    int v = 0;
    for (size_t i = pos; i < pos + n; i++) {
        if (s[i] < '0' || s[i] > '9')
            return false;
        v = v * 10 + (s[i] - '0');
    }
    *out = v;
    return true;
}

} // namespace

bool parse_timestamp(const std::string &s, Timestamp *out)
{
    int y, mo, d, h, mi, se;
    if (s.size() != 19 || s[4] != '-' || s[7] != '-' || (s[10] != ' ' && s[10] != 'T') ||
        s[13] != ':' || s[16] != ':')
        return false;
    if (!digits(s, 0, 4, &y) || !digits(s, 5, 2, &mo) || !digits(s, 8, 2, &d) ||
        !digits(s, 11, 2, &h) || !digits(s, 14, 2, &mi) || !digits(s, 17, 2, &se))
        return false;
    if (!trl::valid_date(y, mo, d) || h > 23 || mi > 59 || se > 59)
        return false;
    *out = trl::days_from_civil(y, mo, d) * trl::kSecondsPerDay + h * 3600 + mi * 60 + se;
    return true;
}

bool parse_month(const std::string &s, int *year, int *month)
{
    if (s.size() != 7 || s[4] != '-')
        return false;
    if (!digits(s, 0, 4, year) || !digits(s, 5, 2, month))
        return false;
    return *month >= 1 && *month <= 12 && *year >= 2000 && *year < 2100;
}

Timestamp month_start(int year, int month)
{
    return trl::days_from_civil(year, month, 1) * trl::kSecondsPerDay;
}

Timestamp month_end(int year, int month)
{
    return month == 12 ? month_start(year + 1, 1) : month_start(year, month + 1);
}

int64_t day_number(Timestamp t)
{
    int64_t d = t / trl::kSecondsPerDay;
    if (t % trl::kSecondsPerDay < 0)
        d--;
    return d;
}

int64_t second_of_day(Timestamp t)
{
    return t - day_number(t) * trl::kSecondsPerDay;
}

int iso_weekday(Timestamp t)
{
    return trl::weekday_of_day(day_number(t));
}

std::string format_date(Timestamp t)
{
    int y, m, d;
    trl::civil_from_days(day_number(t), &y, &m, &d);
    char buf[16];
    std::snprintf(buf, sizeof buf, "%04d-%02d-%02d", y, m, d);
    return buf;
}

std::string format_clock(Timestamp t)
{
    int64_t s = second_of_day(t);
    char buf[16];
    std::snprintf(buf, sizeof buf, "%02d:%02d:%02d", static_cast<int>(s / 3600),
                  static_cast<int>(s / 60 % 60), static_cast<int>(s % 60));
    return buf;
}

std::string format_duration(int64_t secs)
{
    char buf[32];
    if (secs >= 3600)
        std::snprintf(buf, sizeof buf, "%lld:%02lld:%02lld", static_cast<long long>(secs / 3600),
                      static_cast<long long>(secs / 60 % 60), static_cast<long long>(secs % 60));
    else
        std::snprintf(buf, sizeof buf, "%lld:%02lld", static_cast<long long>(secs / 60),
                      static_cast<long long>(secs % 60));
    return buf;
}

std::string format_month(int year, int month)
{
    char buf[16];
    std::snprintf(buf, sizeof buf, "%04d-%02d", year, month);
    return buf;
}
