#include "usage.h"
#include "bill.h"
#include "estimate.h"

#include <string.h>

/* Register value on a day: the actual read taken that day, else an estimate. */
static int value_at(const struct hist *h, const struct region *rg, int day, double *value,
                    int *basis)
{
    struct estimate e;
    int i = hist_on(h, day);

    if (i >= 0) {
        *value = h->r[i].value;
        *basis = EST_NONE;
        return 0;
    }
    if (estimate_at(h, rg, day, &e) < 0)
        return -1;
    *value = e.value;
    *basis = e.basis;
    return 0;
}

static int measure(const struct hist *h, const struct region *rg, const struct period *p,
                   struct reg_use *ru)
{
    if (value_at(h, rg, p->from, &ru->start, &ru->est_start) < 0 ||
        value_at(h, rg, p->to, &ru->end, &ru->est_end) < 0)
        return EX_NO_ESTIMATE;
    ru->kwh = reg_advance(ru->start, ru->end, h->wrap);
    if (ru->kwh < 0)
        return EX_NEGATIVE;
    ru->present = 1;
    return EX_NONE;
}

int usage_for(const struct readbook *rb, const struct account *a, const struct terms *t,
              const struct period *p, struct usage *u)
{
    int reg, rc, has_tou;

    memset(u, 0, sizeof *u);
    for (reg = 0; reg < NREG; reg++) {
        const struct hist *h = reads_hist(rb, a->meter, reg);
        struct reg_use *ru = &u->r[reg];

        if (h == NULL)
            continue;
        rc = measure(h, t->region, p, ru);
        if (rc != EX_NONE)
            return rc;
        if (ru->est_start != EST_NONE || ru->est_end != EST_NONE)
            u->estimated |= 1u << reg;
        if (ru->est_end != EST_NONE && u->est_basis == EST_NONE)
            u->est_basis = ru->est_end;
    }

    has_tou = u->r[REG_PK].present || u->r[REG_SH].present || u->r[REG_OP].present;
    if (t->tariff->kind == TK_TOU) {
        if (has_tou) {
            u->peak = u->r[REG_PK].kwh;
            u->shoulder = u->r[REG_SH].kwh;
            u->offpeak = u->r[REG_OP].kwh;
            /* a general register next to the time-of-use ones is billed off-peak */
            u->offpeak += u->r[REG_E1].kwh;
        } else if (u->r[REG_E1].present) {
            double share[3];

            region_tou_shares(t->region, p, share);
            u->peak = u->r[REG_E1].kwh * share[0];
            u->shoulder = u->r[REG_E1].kwh * share[1];
            u->offpeak = u->r[REG_E1].kwh * share[2];
            u->apportioned = 1;
        } else {
            return EX_NO_READS;
        }
    } else {
        u->anytime = u->r[REG_E1].kwh + u->r[REG_PK].kwh + u->r[REG_SH].kwh + u->r[REG_OP].kwh;
    }

    if (a->flags & ACC_CL)
        u->cl = u->r[REG_CL].kwh;
    else if (t->tariff->kind == TK_TOU)
        u->offpeak += u->r[REG_CL].kwh;
    else
        u->anytime += u->r[REG_CL].kwh;
    u->export_kwh = u->r[REG_EX].kwh;
    u->import_kwh = u->anytime + u->peak + u->shoulder + u->offpeak + u->cl;
    return EX_NONE;
}
