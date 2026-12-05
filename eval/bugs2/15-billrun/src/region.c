#include "region.h"
#include "date.h"

#include <limits.h>
#include <string.h>

static const struct region *last_region;

const struct region *region_find(const char *code)
{
    int i;

    if (last_region != NULL && strcmp(last_region->code, code) == 0)
        return last_region;
    for (i = 0; i < region_count; i++) {
        if (strcmp(region_table[i].code, code) == 0) {
            last_region = &region_table[i];
            return last_region;
        }
    }
    return NULL;
}

/*
 * Levy rate averaged over period p, weighted by days.  Days before the levy
 * was introduced count at zero.
 */
double region_levy(const struct region *rg, const struct period *p)
{
    double rate = 0.0;
    int i;

    for (i = 0; i < rg->nlevy; i++) {
        int start = rg->levy[i].start;
        int end = i + 1 < rg->nlevy ? rg->levy[i + 1].start : INT_MAX;
        struct cover c;

        if (end <= p->from || start >= p->to)
            continue;
        period_cover(p, start, end, &c);
        rate += rg->levy[i].rate * c.share;
    }
    return rate;
}

/* Time-of-use shares over period p, weighted by the days in each month. */
void region_tou_shares(const struct region *rg, const struct period *p, double share[3])
{
    int day = p->from;
    int k;

    for (k = 0; k < 3; k++)
        share[k] = 0.0;
    while (day < p->to) {
        int y, m, d, next;
        struct cover c;

        date_to_ymd(day, &y, &m, &d);
        next = date_from_ymd(y, m, 1) + date_month_days(y, m);
        period_cover(p, day, next, &c);
        for (k = 0; k < 3; k++)
            share[k] += rg->tou_share[m - 1][k] * c.share;
        day = next;
    }
}

double region_typical(const struct region *rg, int day)
{
    return rg->typical_daily[date_month(day) - 1];
}
