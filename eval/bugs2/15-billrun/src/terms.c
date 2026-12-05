#include "terms.h"
#include "bill.h"

int terms_for(const struct account *a, const struct period *p, struct terms *t)
{
    t->tariff = tariff_find(a->tariff);
    if (t->tariff == NULL)
        return EX_TARIFF;
    t->region = region_find(a->region);
    if (t->region == NULL)
        return EX_REGION;
    t->nparts = tariff_parts(t->tariff, p, t->parts, MAX_PARTS);
    if (t->nparts <= 0)
        return EX_NO_PRICES;
    t->levy_rate = region_levy(t->region, p);
    feedin_terms(a, p, &t->fit);
    return EX_NONE;
}
