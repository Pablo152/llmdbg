#ifndef BILLRUN_SEASON_H
#define BILLRUN_SEASON_H

#include "account.h"
#include "period.h"

/*
 * Climate zones (zone_tab.c).  During a zone's winter the first block of an
 * inclining-block tariff is larger by the winter's factor.
 */
struct winter {
    int from, to;           /* [from, to) */
    double factor;
};

struct zone {
    const char *code;
    const char *name;
    int nwinter;
    const struct winter *winter;
};

extern const struct zone zone_table[];
extern const int zone_count;

/* Winter allowance of one account for one period. */
struct season_terms {
    const struct zone *zone;
    const struct winter *winter;    /* the winter the cycle opened in, or NULL */
    int days;                       /* days of the period in that winter */
    double share;                   /* ... as a fraction of the period */
    double factor;                  /* first-block allowance multiplier */
};

const struct zone *zone_find(const char *code);
const struct winter *zone_winter(const struct zone *z, int day);
int season_terms(const struct account *a, const struct period *p, struct season_terms *st);

#endif
