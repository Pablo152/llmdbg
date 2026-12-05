#include "feedin.h"
#include "date.h"

#include <limits.h>
#include <string.h>

const struct fit_plan *fit_plan_get(int code)
{
    if (code <= FIT_NONE || code >= FIT_NCODES)
        return NULL;
    return &fit_plan_table[code];
}

int fit_plan_parse(const char *tag)
{
    int i;

    if (*tag == '\0')
        return FIT_NONE;
    for (i = FIT_NONE + 1; i < FIT_NCODES; i++)
        if (strcmp(fit_plan_table[i].tag, tag) == 0)
            return i;
    return -1;
}

/*
 * Exports are credited from the agreement's start date until the plan
 * closes, at the rate in force on each day.
 */
int feedin_terms(const struct account *a, const struct period *p, struct feedin_terms *ft)
{
    const struct fit_plan *plan = fit_plan_get(a->fit);
    double sum = 0.0;
    struct cover c;
    int end, i;

    ft->plan = plan;
    ft->days = 0;
    ft->share = 0.0;
    ft->rate = 0.0;
    if (plan == NULL)
        return 0;
    end = plan->closes > 0 ? plan->closes : INT_MAX;
    if (a->fit_start >= end || a->fit_start >= p->to || end <= p->from)
        return 0;

    ft->days = period_cover(p, a->fit_start, end, &c);
    ft->share = c.share;
    for (i = 0; i < plan->nep; i++) {
        int ep_start = plan->ep[i].start;
        int ep_end = i + 1 < plan->nep ? plan->ep[i + 1].start : INT_MAX;

        sum += plan->ep[i].rate * date_overlap(ep_start, ep_end, c.from, c.to);
    }
    ft->rate = sum / ft->days;
    return 0;
}
