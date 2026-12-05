#ifndef BILLRUN_PERIOD_H
#define BILLRUN_PERIOD_H

#include "account.h"
#include "reads.h"

#define READ_WINDOW 4           /* a read this many days off schedule still counts */
#define MIN_PERIOD_DAYS 14

enum period_status {
    PERIOD_OK,
    PERIOD_NO_READS,
    PERIOD_NOT_STARTED,
    PERIOD_SHORT
};

/* Billing period [from, to) of one account in one cycle. */
struct period {
    int from, to;
    int days;
    int sched_from, sched_to;   /* scheduled read days */
    char from_type, to_type;    /* read type at each end; 'X' = estimated, 'I' = first read */
};

/* The days of a billing period that fall into some window. */
struct cover {
    int from, to;               /* the covered days [from, to) */
    int days;
    double share;               /* days / days of the period */
};

int period_for(const struct readbook *rb, const struct account *a, int cycle_y, int cycle_m,
               struct period *p);
int period_cover(const struct period *p, int from, int to, struct cover *c);

#endif
