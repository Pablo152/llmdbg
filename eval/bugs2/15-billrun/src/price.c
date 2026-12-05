#include "price.h"
#include "concession.h"

/* Usage of one epoch part under an inclining block tariff. */
static double block_charge(double kwh, double allowance, double rate1, double rate2)
{
    if (kwh <= allowance)
        return kwh * rate1;
    return allowance * rate1 + (kwh - allowance) * rate2;
}

/*
 * Usage is spread evenly over the period, so each price epoch gets its
 * share of the kWh by days.  Block allowances are per day as well, raised
 * by the winter factor.
 */
static double energy_charge(const struct terms *t, const struct usage *u)
{
    double sum = 0.0;
    int i;

    for (i = 0; i < t->nparts; i++) {
        const struct epoch_part *pt = &t->parts[i];
        const struct tariff_epoch *ep = pt->ep;

        switch (t->tariff->kind) {
        case TK_FLAT:
            sum += u->anytime * pt->weight * ep->rate1;
            break;
        case TK_BLOCK:
            sum += block_charge(u->anytime * pt->weight,
                                ep->block_daily * pt->days * t->season.factor,
                                ep->rate1, ep->rate2);
            break;
        case TK_TOU:
            sum += pt->weight * (u->peak * ep->peak + u->shoulder * ep->shoulder +
                                 u->offpeak * ep->offpeak);
            break;
        }
    }
    return sum;
}

static double supply_charge(const struct terms *t)
{
    double sum = 0.0;
    int i;

    for (i = 0; i < t->nparts; i++)
        sum += t->parts[i].ep->supply * t->parts[i].days;
    return sum;
}

static double cl_charge(const struct terms *t, const struct usage *u)
{
    double sum = 0.0;
    int i;

    for (i = 0; i < t->nparts; i++) {
        const struct epoch_part *pt = &t->parts[i];

        sum += u->cl * pt->weight * pt->ep->cl_rate + pt->ep->cl_supply * pt->days;
    }
    return sum;
}

/* Concession on usage and supply charges (in cents) for the covered part of the period. */
static double concession_amount(const struct conc_terms *ct, cents_t usage_supply)
{
    switch (ct->type->kind) {
    case CK_DAILY:
        return ct->type->daily * ct->days;
    case CK_PERCENT:
        return ct->type->pct * money_dollars(usage_supply) * ct->share;
    }
    return 0.0;
}

void price_bill(const struct account *a, const struct period *p, const struct terms *t,
                const struct usage *u, struct bill *b)
{
    cents_t usage_supply;
    double green_share;
    cents_t taxable;

    b->kwh = u->import_kwh;
    b->cl_kwh = u->cl;
    b->export_kwh = u->export_kwh;
    b->estimated = u->estimated;
    b->est_basis = u->est_basis;
    b->apportioned = u->apportioned;
    b->levy_rate = t->levy_rate;
    b->conc_days = t->conc.days;
    b->conc_grace = t->conc.grace;
    b->renewal_due = conc_renewal_due(&t->conc, p);

    b->energy = money_round(energy_charge(t, u));
    b->cl = (a->flags & ACC_CL) ? money_round(cl_charge(t, u)) : 0;
    b->supply = money_round(supply_charge(t));
    usage_supply = b->energy + b->cl + b->supply;

    /* no levy for the part of the period a medical concession covers */
    b->levy = money_round(u->import_kwh * t->levy_rate * (1.0 - t->conc.levy_exempt));
    green_share = a->green_pct / 100.0;     /* 0 without the GreenPower option */
    b->green = money_round(u->import_kwh * GREEN_RATE * green_share);

    b->conc = money_round(concession_amount(&t->conc, usage_supply));
    if (b->conc > usage_supply)
        b->conc = usage_supply;

    b->feedin = 0;
    if (t->fit.days > 0)
        b->feedin = money_round(u->export_kwh * t->fit.rate * t->fit.share);

    /* concessions reduce the price, so GST is charged on what is left */
    taxable = usage_supply + b->levy + b->green - b->conc;
    b->gst = money_round(money_dollars(taxable) * GST_RATE);
    b->total = taxable + b->gst - b->feedin;
}
