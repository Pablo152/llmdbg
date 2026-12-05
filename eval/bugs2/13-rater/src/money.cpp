#include "money.h"

#include <cstdio>

Money round_cents(Money m)
{
    if (m >= 0)
        return (m + kCent / 2) / kCent * kCent;
    return -((-m + kCent / 2) / kCent * kCent);
}

std::string format_money(Money m)
{
    Money c = round_cents(m) / kCent;
    long long a = c < 0 ? -c : c;
    char buf[32];
    std::snprintf(buf, sizeof buf, "%s%lld.%02lld", c < 0 ? "-" : "", a / 100, a % 100);
    return buf;
}

std::string format_money4(Money m)
{
    long long a = m < 0 ? -m : m;
    char buf[32];
    std::snprintf(buf, sizeof buf, "%s%lld.%04lld", m < 0 ? "-" : "", a / 10000, a % 10000);
    return buf;
}
