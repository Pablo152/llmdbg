#include "fixed.h"

#include <cstdio>
#include <cstdlib>

bool parse_uint(const char* s, size_t n, uint64_t* out)
{
    if (n == 0 || n > 19)
        return false;
    uint64_t v = 0;
    for (size_t i = 0; i < n; i++) {
        if (s[i] < '0' || s[i] > '9')
            return false;
        v = v * 10 + uint64_t(s[i] - '0');
    }
    *out = v;
    return true;
}

bool parse_qty(const char* s, size_t n, Qty* out)
{
    uint64_t v;
    if (!parse_uint(s, n, &v) || v > 1000000000ULL)
        return false;
    *out = Qty(v);
    return true;
}

bool parse_price(const char* s, size_t n, Price* out)
{
    size_t i = 0;
    Price whole = 0;
    if (n == 0)
        return false;
    while (i < n && s[i] != '.') {
        if (s[i] < '0' || s[i] > '9' || i >= 9)
            return false;
        whole = whole * 10 + (s[i] - '0');
        i++;
    }
    if (i == 0)
        return false;
    Price frac = 0;
    if (i < n) {
        i++;  // '.'
        Price scale = kPriceScale / 10;
        if (i == n)
            return false;
        for (; i < n; i++) {
            if (s[i] < '0' || s[i] > '9' || scale == 0)
                return false;
            frac += (s[i] - '0') * scale;
            scale /= 10;
        }
    }
    *out = whole * kPriceScale + frac;
    return true;
}

std::string format_price(Price p)
{
    if (p == kNoPrice)
        return "-";
    bool neg = p < 0;
    if (neg)
        p = -p;
    Price whole = p / kPriceScale;
    Price frac = p % kPriceScale;
    char buf[48];
    if (frac % 100 == 0)
        std::snprintf(buf, sizeof buf, "%s%lld.%02lld", neg ? "-" : "", (long long)whole, (long long)(frac / 100));
    else if (frac % 10 == 0)
        std::snprintf(buf, sizeof buf, "%s%lld.%03lld", neg ? "-" : "", (long long)whole, (long long)(frac / 10));
    else
        std::snprintf(buf, sizeof buf, "%s%lld.%04lld", neg ? "-" : "", (long long)whole, (long long)frac);
    return buf;
}

static std::string group_thousands(unsigned long long v)
{
    std::string digits = std::to_string(v);
    std::string out;
    for (size_t i = 0; i < digits.size(); i++) {
        if (i != 0 && (digits.size() - i) % 3 == 0)
            out += ',';
        out += digits[i];
    }
    return out;
}

std::string format_qty(Qty q)
{
    if (q < 0)
        return "-" + group_thousands((unsigned long long)(-q));
    return group_thousands((unsigned long long)q);
}

std::string format_amount(Amount a)
{
    bool neg = a < 0;
    unsigned long long v = (unsigned long long)(neg ? -a : a);
    unsigned long long cents = (v + 50) / 100;
    char frac[8];
    std::snprintf(frac, sizeof frac, ".%02llu", cents % 100);
    return (neg ? "-" : "") + group_thousands(cents / 100) + frac;
}

std::string format_change(Price from, Price to)
{
    if (from <= 0 || from == kNoPrice || to == kNoPrice)
        return "-";
    // hundredths of a percent, rounded half away from zero
    long long num = (long long)(to - from) * 10000;
    long long q = num / from;
    long long r = num % from;
    if (2 * std::llabs(r) >= from)
        q += num < 0 ? -1 : 1;
    char buf[32];
    std::snprintf(buf, sizeof buf, "%s%lld.%02lld%%", q < 0 ? "-" : "+", std::llabs(q) / 100, std::llabs(q) % 100);
    return buf;
}

bool within_band(Price a, Price b, int bp)
{
    Price d = a > b ? a - b : b - a;
    // b is at most a few million in price units and bp at most 10000.
    return d * 10000 <= b * bp;
}
