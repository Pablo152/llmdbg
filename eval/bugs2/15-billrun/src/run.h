#ifndef BILLRUN_RUN_H
#define BILLRUN_RUN_H

#include "account.h"
#include "audit.h"
#include "bill.h"
#include "reads.h"
#include "stats.h"

struct run {
    const struct account_set *accounts;
    const struct readbook *reads;
    int cycle_y, cycle_m;
    const char *only;           /* bill just this account */
    struct bill *bills;         /* one per account processed, in account order */
    int nbills;
    struct stats stats;
    struct audit audit;
};

int billing_run(struct run *r);
void run_free(struct run *r);

#endif
