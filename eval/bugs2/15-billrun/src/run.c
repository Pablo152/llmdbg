#include "run.h"
#include "diag.h"
#include "period.h"

#include <stdlib.h>
#include <string.h>

static int period_exception(int rc)
{
    switch (rc) {
    case PERIOD_NO_READS:
        return EX_NO_READS;
    case PERIOD_NOT_STARTED:
        return EX_NOT_STARTED;
    case PERIOD_SHORT:
        return EX_SHORT_PERIOD;
    }
    return EX_NONE;
}

/*
 * Bill every account (or just r->only) for the cycle.  Bills are kept in
 * account order; the report sorts them by route.  Returns the number of
 * accounts processed.
 */
int billing_run(struct run *r)
{
    int i;

    r->bills = calloc((size_t)(r->accounts->n > 0 ? r->accounts->n : 1), sizeof *r->bills);
    if (r->bills == NULL)
        diag_fatal("out of memory");
    r->nbills = 0;
    stats_init(&r->stats);
    audit_init(&r->audit);

    for (i = 0; i < r->accounts->n; i++) {
        const struct account *a = &r->accounts->v[i];
        struct period p;
        struct bill *b;
        int rc;

        if (r->only != NULL && strcmp(a->id, r->only) != 0)
            continue;
        b = &r->bills[r->nbills++];
        b->acct = a;
        rc = period_for(r->reads, a, r->cycle_y, r->cycle_m, &p);
        if (rc == PERIOD_OK)
            bill_account(r->reads, a, &p, b);
        else
            b->status = period_exception(rc);
        audit_bill(&r->audit, r->reads, b);
        stats_add(&r->stats, b);
    }
    return r->nbills;
}

void run_free(struct run *r)
{
    audit_free(&r->audit);
    free(r->bills);
    r->bills = NULL;
    r->nbills = 0;
}
