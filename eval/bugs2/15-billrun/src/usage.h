#ifndef BILLRUN_USAGE_H
#define BILLRUN_USAGE_H

#include "account.h"
#include "period.h"
#include "reads.h"
#include "terms.h"

struct reg_use {
    int present;
    double start, end;      /* register values at the ends of the period */
    double kwh;
    int est_start;          /* enum est_basis; EST_NONE for an actual read */
    int est_end;
};

/* Consumption of one account over one period, by what it is billed as. */
struct usage {
    struct reg_use r[NREG];
    double anytime;
    double peak, shoulder, offpeak;
    double cl;
    double export_kwh;
    double import_kwh;      /* everything billed as consumption */
    unsigned estimated;     /* registers with an estimate at either end */
    int est_basis;          /* how the closing read was estimated, if it was */
    int apportioned;        /* time-of-use split taken from the regional profile */
};

int usage_for(const struct readbook *rb, const struct account *a, const struct terms *t,
              const struct period *p, struct usage *u);

#endif
