// Prices, quantities and amounts as scaled integers.
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>

// Prices in 1/10000 of the currency unit.
using Price = int64_t;
using Qty = int64_t;
// Amounts (price x quantity) in 1/10000 of the currency unit.
using Amount = int64_t;

constexpr Price kPriceScale = 10000;
constexpr Price kNoPrice = INT64_MIN;

bool parse_price(const char* s, size_t n, Price* out);
bool parse_qty(const char* s, size_t n, Qty* out);
bool parse_uint(const char* s, size_t n, uint64_t* out);

// 51.2 -> "51.20", 0.1234 -> "0.1234"
std::string format_price(Price p);
// 1234567 -> "1,234,567"
std::string format_qty(Qty q);
// Amount rounded to cents with thousands separators.
std::string format_amount(Amount a);
// Basis points of a price move, e.g. "+1.25%"
std::string format_change(Price from, Price to);

inline Amount notional(Price p, Qty q) { return p * q; }

// |a - b| <= b * bp / 10000, computed without overflow for exchange-sized values.
bool within_band(Price a, Price b, int bp);
