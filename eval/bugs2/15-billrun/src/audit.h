#ifndef BILLRUN_AUDIT_H
#define BILLRUN_AUDIT_H

#include "bill.h"
#include "reads.h"

/* Bills that a person has to look at before they go out. */
enum hold_reason {
    HOLD_NONE,
    HOLD_HIGH_USE,          /* much more than the same time last year */
    HOLD_LOW_USE,           /* much less than the same time last year */
    HOLD_CREDIT,            /* the bill is a credit */
    HOLD_HIGH_TOTAL,
    HOLD_OLD_READ,          /* estimated, and no actual read for a long time */
    HOLD_NREASONS
};

struct hold {
    const struct bill *bill;
    int reason;
    double daily;           /* this period, kWh/day */
    double last_year;       /* same period last year, kWh/day (0 if unknown) */
    int last_actual;        /* day of the last actual read */
};

struct audit {
    struct hold *v;
    int n, cap;
    int checked;
    int compared;           /* bills with a usable comparison to last year */
    int by_reason[HOLD_NREASONS];
};

void audit_init(struct audit *au);
void audit_bill(struct audit *au, const struct readbook *rb, const struct bill *b);
void audit_free(struct audit *au);
const char *hold_reason_text(int reason);

#endif
