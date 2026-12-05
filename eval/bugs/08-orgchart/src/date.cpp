#include "date.h"

#include <cctype>
#include <cstdio>

namespace {

bool leap(int y)
{
    return (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
}

int daysInMonth(int y, int m)
{
    static const int table[12] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};
    if (m == 2 && leap(y))
        return 29;
    return table[m - 1];
}

bool digits(const std::string& s, size_t pos, size_t n, int& value)
{
    if (pos + n > s.size())
        return false;
    int v = 0;
    for (size_t i = 0; i < n; ++i) {
        unsigned char c = static_cast<unsigned char>(s[pos + i]);
        if (!std::isdigit(c))
            return false;
        v = v * 10 + (c - '0');
    }
    value = v;
    return true;
}

} // namespace

bool Date::parse(const std::string& text, Date& out)
{
    if (text.size() != 10 || text[4] != '-' || text[7] != '-')
        return false;
    Date d;
    if (!digits(text, 0, 4, d.year) || !digits(text, 5, 2, d.month) || !digits(text, 8, 2, d.day))
        return false;
    if (!d.valid())
        return false;
    out = d;
    return true;
}

bool Date::valid() const
{
    if (year < 1900 || year > 2100)
        return false;
    if (month < 1 || month > 12)
        return false;
    return day >= 1 && day <= daysInMonth(year, month);
}

std::string Date::str() const
{
    char buf[16];
    std::snprintf(buf, sizeof buf, "%04d-%02d-%02d", year, month, day);
    return buf;
}

long Date::ordinal() const
{
    // Howard Hinnant's days_from_civil.
    long y = year;
    unsigned m = static_cast<unsigned>(month);
    unsigned d = static_cast<unsigned>(day);
    y -= m <= 2;
    const long era = (y >= 0 ? y : y - 399) / 400;
    const unsigned yoe = static_cast<unsigned>(y - era * 400);
    const unsigned doy = (153 * (m + (m > 2 ? -3 : 9)) + 2) / 5 + d - 1;
    const unsigned doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    return era * 146097 + static_cast<long>(doe) - 719468;
}

int yearsBetween(const Date& from, const Date& to)
{
    int years = to.year - from.year;
    if (to.month < from.month || (to.month == from.month && to.day < from.day))
        --years;
    return years < 0 ? 0 : years;
}
