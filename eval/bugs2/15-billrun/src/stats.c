#include "stats.h"
#include "region.h"
#include "tariff.h"

#include <string.h>

/* Upper limits of the average-daily-use bands, kWh/day; the last is open. */
const double stats_band_limit[NBANDS] = { 5.0, 10.0, 15.0, 20.0, 30.0, 50.0, 0.0 };

void stats_init(struct stats *s)
{
    memset(s, 0, sizeof *s);
}

static int tariff_slot(const char *code)
{
    int i;

    for (i = 0; i < tariff_count && i < STATS_TARIFFS - 1; i++)
        if (strcmp(tariff_table[i].code, code) == 0)
            return i;
    return STATS_TARIFFS - 1;
}

static int region_slot(const char *code)
{
    int i;

    for (i = 0; i < region_count && i < STATS_REGIONS - 1; i++)
        if (strcmp(region_table[i].code, code) == 0)
            return i;
    return STATS_REGIONS - 1;
}

static int band_of(double daily)
{
    int i;

    for (i = 0; i < NBANDS - 1; i++)
        if (daily < stats_band_limit[i])
            return i;
    return NBANDS - 1;
}

void stats_add(struct stats *s, const struct bill *b)
{
    const struct account *a = b->acct;
    struct tariff_tally *tt;
    struct region_tally *rt;
    double daily;

    if (b->status != EX_NONE) {
        s->not_billed++;
        s->exceptions[b->status]++;
        return;
    }
    s->billed++;

    tt = &s->tariff[tariff_slot(a->tariff)];
    tt->n++;
    tt->kwh += b->kwh;
    tt->usage += b->energy + b->cl;
    tt->supply += b->supply;
    tt->total += b->total;

    rt = &s->region[region_slot(a->region)];
    rt->n++;
    rt->kwh += b->kwh;
    rt->levy += b->levy;

    if (a->conc != CONC_NONE) {
        struct conc_tally *ct = &s->conc[a->conc];

        ct->accounts++;
        s->cover[b->conc_status]++;
        if (b->conc > 0) {
            ct->granted++;
            ct->days += b->conc_days;
            ct->amount += b->conc;
        }
        if (b->renewal_due)
            s->renewals++;
    }

    if (a->fit != FIT_NONE) {
        s->fit[a->fit].n++;
        s->fit[a->fit].kwh += b->export_kwh;
        s->fit[a->fit].credit += b->feedin;
    }

    if (b->estimated) {
        s->estimated++;
        s->est_basis[b->est_basis]++;
        if (b->remote)
            s->remote_est++;
    } else {
        s->actual++;
    }
    if (b->apportioned)
        s->apportioned++;
    if (b->from_type == 'I')
        s->first_bills++;

    daily = b->kwh / b->days;
    s->band[band_of(daily)]++;
    if (daily > s->max_daily) {
        s->max_daily = daily;
        s->max_daily_acct = a;
    }

    s->kwh += b->kwh;
    s->export_kwh += b->export_kwh;
    s->energy += b->energy;
    s->cl += b->cl;
    s->supply += b->supply;
    s->levy += b->levy;
    s->green += b->green;
    s->concession += b->conc;
    s->feedin += b->feedin;
    s->gst += b->gst;
    s->total += b->total;
}
