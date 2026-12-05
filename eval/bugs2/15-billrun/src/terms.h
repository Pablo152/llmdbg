#ifndef BILLRUN_TERMS_H
#define BILLRUN_TERMS_H

#include "account.h"
#include "concession.h"
#include "feedin.h"
#include "period.h"
#include "region.h"
#include "season.h"
#include "tariff.h"

/*
 * Everything about an account's contract that applies to one period.
 * terms_for() fills in all but the winter and concession terms
 * (season_terms() and conc_terms()).
 */
struct terms {
    const struct tariff *tariff;
    const struct region *region;
    struct epoch_part parts[MAX_PARTS];
    int nparts;
    double levy_rate;               /* $/kWh, averaged over the period */
    struct season_terms season;
    struct conc_terms conc;
    struct feedin_terms fit;
};

int terms_for(const struct account *a, const struct period *p, struct terms *t);

#endif
