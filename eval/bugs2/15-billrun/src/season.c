#include "season.h"
#include "region.h"

#include <stddef.h>
#include <string.h>

static const struct zone *last_zone;

const struct zone *zone_find(const char *code)
{
    int i;

    if (last_zone != NULL && strcmp(last_zone->code, code) == 0)
        return last_zone;
    for (i = 0; i < zone_count; i++) {
        if (strcmp(zone_table[i].code, code) == 0) {
            last_zone = &zone_table[i];
            return last_zone;
        }
    }
    return NULL;
}

/* The climate zone of the region an account is in. */
static const struct zone *account_zone(const struct account *a)
{
    const struct region *rg = region_find(a->region);

    return rg != NULL ? zone_find(rg->zone) : NULL;
}

/* The winter of zone z that `day' falls in, or NULL. */
const struct winter *zone_winter(const struct zone *z, int day)
{
    int i;

    for (i = 0; i < z->nwinter; i++)
        if (z->winter[i].from <= day && day < z->winter[i].to)
            return &z->winter[i];
    return NULL;
}

/*
 * Winter allowance of an account for period p.  Under the regulator's
 * determination a bill is a winter bill if its cycle opens in the zone's
 * winter, that is if the scheduled opening read day falls in it; the larger
 * first block then applies to the days of the period inside that winter.
 */
int season_terms(const struct account *a, const struct period *p, struct season_terms *st)
{
    struct cover c;

    st->zone = NULL;
    st->winter = NULL;
    st->days = 0;
    st->share = 0.0;
    st->factor = 1.0;
    st->zone = account_zone(a);
    if (st->zone == NULL)
        return 0;
    st->winter = zone_winter(st->zone, p->sched_from);
    if (st->winter == NULL)
        return 0;

    st->days = period_cover(p, st->winter->from, st->winter->to, &c);
    st->share = c.share;
    st->factor = 1.0 + (st->winter->factor - 1.0) * st->share;
    return 0;
}
