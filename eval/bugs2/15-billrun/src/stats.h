#ifndef BILLRUN_STATS_H
#define BILLRUN_STATS_H

#include "bill.h"
#include "cardreg.h"
#include "concession.h"
#include "estimate.h"
#include "feedin.h"

#define STATS_TARIFFS 8
#define STATS_REGIONS 12
#define NBANDS 7

struct tariff_tally {
    int n;
    double kwh;
    cents_t usage;              /* energy and controlled load */
    cents_t supply;
    cents_t total;
};

struct region_tally {
    int n;
    double kwh;
    cents_t levy;
};

struct conc_tally {
    int accounts;               /* accounts with this concession */
    int granted;                /* ... that got a concession this cycle */
    long days;
    cents_t amount;
};

struct fit_tally {
    int n;
    double kwh;
    cents_t credit;
};

struct stats {
    int billed;
    int not_billed;
    int exceptions[EX_NCODES];
    struct tariff_tally tariff[STATS_TARIFFS];
    struct region_tally region[STATS_REGIONS];
    struct conc_tally conc[CONC_NCODES];
    int cover[CV_NSTATUS];
    int renewals;
    struct fit_tally fit[FIT_NCODES];
    int actual;
    int estimated;
    int remote_est;             /* ... on remotely read meters */
    int apportioned;
    int first_bills;
    int est_basis[EST_NBASIS];
    int band[NBANDS];
    double max_daily;
    const struct account *max_daily_acct;
    double kwh;
    double export_kwh;
    cents_t energy, cl, supply, levy, green, concession, feedin, gst, total;
};

extern const double stats_band_limit[NBANDS];

void stats_init(struct stats *s);
void stats_add(struct stats *s, const struct bill *b);

#endif
