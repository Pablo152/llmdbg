// Money amounts in ten-thousandths of a euro (the rules library's scale).
#pragma once

#include <cstdint>
#include <string>

using Money = int64_t;

constexpr Money kCent = 100;

// Rounds to whole cents, halves away from zero.
Money round_cents(Money m);
// "12.34" (always two decimals; the value must already be whole cents or
// it is rounded first).
std::string format_money(Money m);
// "12.3456"
std::string format_money4(Money m);
