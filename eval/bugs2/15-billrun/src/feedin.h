#ifndef BILLRUN_FEEDIN_H
#define BILLRUN_FEEDIN_H

#include "account.h"
#include "period.h"

enum fit_code { FIT_NONE, FIT_PFIT, FIT_SFIT, FIT_TFIT, FIT_NCODES };

struct fit_epoch {
    int start;
    double rate;            /* $/kWh exported */
};

struct fit_plan {
    int code;
    const char *tag;
    const char *name;
    int closes;             /* first day the plan no longer pays, 0 = open */
    int nep;
    const struct fit_epoch *ep;
};

/* Feed-in terms of one account for one period. */
struct feedin_terms {
    const struct fit_plan *plan;
    int days;               /* days of the period the agreement pays for */
    double share;           /* ... as a fraction of the period */
    double rate;            /* average rate over those days */
};

extern const struct fit_plan fit_plan_table[FIT_NCODES];

const struct fit_plan *fit_plan_get(int code);
int fit_plan_parse(const char *tag);
int feedin_terms(const struct account *a, const struct period *p, struct feedin_terms *ft);

#endif
