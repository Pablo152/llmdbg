#ifndef BILLRUN_ESTIMATE_H
#define BILLRUN_ESTIMATE_H

#include "reads.h"
#include "region.h"

enum est_basis {
    EST_NONE,
    EST_INTERP,     /* between two actual reads */
    EST_LASTYEAR,   /* same time last year */
    EST_RECENT,     /* average of the last few months */
    EST_TYPICAL,    /* typical use for the region */
    EST_NBASIS
};

struct estimate {
    double value;       /* estimated register value */
    double daily;       /* kWh/day the estimate assumes */
    int basis;          /* enum est_basis */
    int base_day;       /* the actual read the estimate starts from */
};

int estimate_at(const struct hist *h, const struct region *rg, int day, struct estimate *e);
const char *est_basis_name(int basis);

#endif
