#include "ticks.h"

static int clamp_band(int band)
{
    if (band < 1)
        return 1;
    if (band > kLiquidityBands)
        return kLiquidityBands;
    return band;
}

static const TickRow& row_for(Price p)
{
    int lo = 0, hi = kTickRowCount - 1;
    while (lo < hi) {
        int mid = (lo + hi + 1) / 2;
        if (kTickRows[mid].lower <= p)
            lo = mid;
        else
            hi = mid - 1;
    }
    return kTickRows[lo];
}

Price tick_size(Price p, int band)
{
    return row_for(p).tick[clamp_band(band) - 1];
}

bool on_tick(Price p, int band)
{
    return p > 0 && p % tick_size(p, band) == 0;
}

Price tick_floor(Price p, int band)
{
    Price t = tick_size(p, band);
    return p - p % t;
}

Price tick_ceil(Price p, int band)
{
    Price t = tick_size(p, band);
    Price r = p % t;
    if (r == 0)
        return p;
    Price up = p - r + t;
    // Moving up may cross into a range with a coarser tick.
    Price t2 = tick_size(up, band);
    if (up % t2 != 0)
        up = up - up % t2 + t2;
    return up;
}
