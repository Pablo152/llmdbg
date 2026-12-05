// Tick-size regime.
#pragma once

#include "fixed.h"

constexpr int kTickRowCount = 19;
constexpr int kLiquidityBands = 6;

struct TickRow {
    Price lower;
    Price tick[kLiquidityBands];
};

extern const TickRow kTickRows[kTickRowCount];

// Tick size for a price in a liquidity band (1..6).
Price tick_size(Price p, int band);
// True if p is a positive multiple of the tick that applies to it.
bool on_tick(Price p, int band);
// Rounds to the nearest valid price at or below / at or above p.
Price tick_floor(Price p, int band);
Price tick_ceil(Price p, int band);
