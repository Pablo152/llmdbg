#include "bill.h"
#include "concession.h"
#include "price.h"
#include "terms.h"
#include "usage.h"

/*
 * Bill one account for period p.  Returns EX_NONE, or the reason the
 * account could not be billed (also left in b->status).
 */
int bill_account(const struct readbook *rb, const struct account *a, const struct period *p,
                 struct bill *b)
{
    const struct meter *m;
    struct terms t;
    struct usage u;
    int rc;

    b->from = p->from;
    b->to = p->to;
    b->days = p->days;
    b->from_type = p->from_type;
    b->to_type = p->to_type;

    season_terms(a, p, &t.season);
    /* the concession team wants the card status even if the bill fails */
    conc_terms(a, p, &t.conc);
    b->conc_status = t.conc.status;

    rc = terms_for(a, p, &t);
    if (rc != EX_NONE) {
        b->status = rc;
        return rc;
    }
    b->tariff_kind = t.tariff->kind;

    rc = usage_for(rb, a, &t, p, &u);
    if (rc != EX_NONE) {
        b->status = rc;
        return rc;
    }

    m = reads_meter(rb, a->meter);
    b->remote = m != NULL && meter_remote(m);
    price_bill(a, p, &t, &u, b);
    b->status = EX_NONE;
    return EX_NONE;
}

const char *exception_text(int code)
{
    static const char *const text[EX_NCODES] = {
        "billed",
        "no reads for the meter",
        "connected after the period",
        "period too short",
        "tariff not in price sheet",
        "unknown network region",
        "period not covered by price sheet",
        "register could not be read or estimated",
        "register went backwards",
    };

    return code >= 0 && code < EX_NCODES ? text[code] : "?";
}
