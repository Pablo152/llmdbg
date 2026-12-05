#ifndef BILLRUN_TARIFF_H
#define BILLRUN_TARIFF_H

#include "period.h"

enum tariff_kind { TK_FLAT, TK_BLOCK, TK_TOU };

/* Prices from a given day on, excluding GST. */
struct tariff_epoch {
    int start;              /* first day these prices apply */
    double supply;          /* $/day */
    double rate1;           /* flat rate, or first block, $/kWh */
    double rate2;           /* second block, $/kWh */
    double block_daily;     /* first-block allowance, kWh/day */
    double peak;            /* time-of-use rates, $/kWh */
    double shoulder;
    double offpeak;
    double cl_rate;         /* controlled load, $/kWh */
    double cl_supply;       /* controlled load, $/day */
};

struct tariff {
    const char *code;
    const char *name;
    int kind;
    int business;
    int nep;
    const struct tariff_epoch *ep;
};

#define MAX_PARTS 6

/* The piece of a billing period that falls into one price epoch. */
struct epoch_part {
    const struct tariff_epoch *ep;
    int from, to;
    int days;
    double weight;          /* days / days of the whole period */
};

extern const struct tariff tariff_table[];
extern const int tariff_count;
extern const char tariff_sheet[];

const struct tariff *tariff_find(const char *code);
const struct tariff_epoch *tariff_epoch_at(const struct tariff *t, int day);
int tariff_parts(const struct tariff *t, const struct period *p, struct epoch_part *parts, int max);
const char *tariff_kind_name(int kind);

#endif
