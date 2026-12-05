#ifndef BILLRUN_REGION_H
#define BILLRUN_REGION_H

#include "period.h"

/* Environmental levy rate from a given day on, $/kWh. */
struct levy_epoch {
    int start;
    double rate;
};

struct region {
    const char *code;
    const char *name;
    const char *zone;           /* climate zone */
    int nlevy;
    const struct levy_epoch *levy;
    double tou_share[12][3];    /* peak, shoulder, off-peak share of use, by month */
    double typical_daily[12];   /* typical household use, kWh/day, by month */
};

extern const struct region region_table[];
extern const int region_count;

const struct region *region_find(const char *code);
double region_levy(const struct region *rg, const struct period *p);
void region_tou_shares(const struct region *rg, const struct period *p, double share[3]);
double region_typical(const struct region *rg, int day);

#endif
