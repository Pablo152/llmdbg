// Simulated trading-day time.
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>

// Microseconds since midnight of the trading day.
using Ts = int64_t;

constexpr Ts kMilli = 1000;
constexpr Ts kSecond = 1000 * kMilli;
constexpr Ts kMinute = 60 * kSecond;
constexpr Ts kHour = 60 * kMinute;

constexpr Ts hms(int h, int m, int s) { return h * kHour + m * kMinute + s * kSecond; }

// Parses HH:MM:SS with an optional fraction of up to six digits.
bool parse_time(const char* s, size_t n, Ts* out);
// HH:MM:SS.mmm
std::string format_time(Ts t);
// HH:MM:SS.uuuuuu
std::string format_time_us(Ts t);

class SimClock {
public:
    Ts now() const { return now_; }
    void advance_to(Ts t)
    {
        if (t > now_)
            now_ = t;
    }

private:
    Ts now_ = 0;
};
