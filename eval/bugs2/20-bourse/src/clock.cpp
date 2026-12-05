#include "clock.h"

#include <cstdio>

static bool two_digits(const char* s, int* v)
{
    if (s[0] < '0' || s[0] > '9' || s[1] < '0' || s[1] > '9')
        return false;
    *v = (s[0] - '0') * 10 + (s[1] - '0');
    return true;
}

bool parse_time(const char* s, size_t n, Ts* out)
{
    if (n < 8 || s[2] != ':' || s[5] != ':')
        return false;
    int h, m, sec;
    if (!two_digits(s, &h) || !two_digits(s + 3, &m) || !two_digits(s + 6, &sec))
        return false;
    if (h > 23 || m > 59 || sec > 59)
        return false;
    Ts frac = 0;
    if (n > 8) {
        if (s[8] != '.' || n == 9 || n > 15)
            return false;
        Ts scale = 100000;
        for (size_t i = 9; i < n; i++) {
            if (s[i] < '0' || s[i] > '9')
                return false;
            frac += (s[i] - '0') * scale;
            scale /= 10;
        }
    }
    *out = hms(h, m, sec) + frac;
    return true;
}

std::string format_time(Ts t)
{
    if (t < 0)
        t = 0;
    char buf[32];
    std::snprintf(buf, sizeof buf, "%02d:%02d:%02d.%03d", int(t / kHour), int(t / kMinute % 60),
                  int(t / kSecond % 60), int(t / kMilli % 1000));
    return buf;
}

std::string format_time_us(Ts t)
{
    if (t < 0)
        t = 0;
    char buf[32];
    std::snprintf(buf, sizeof buf, "%02d:%02d:%02d.%06d", int(t / kHour), int(t / kMinute % 60),
                  int(t / kSecond % 60), int(t % kSecond));
    return buf;
}
