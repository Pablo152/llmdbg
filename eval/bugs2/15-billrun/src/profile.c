#include "profile.h"
#include "date.h"

#include <stddef.h>

/* Registers of one meter are estimated one after the other; remember the last lookup. */
static const struct profile *last_profile;

static const struct profile *lookup(int code)
{
    int i;

    if (last_profile != NULL && last_profile->code == code)
        return last_profile;
    for (i = 0; i < profile_count; i++) {
        if (profile_table[i].code == code) {
            last_profile = &profile_table[i];
            return last_profile;
        }
    }
    return NULL;
}

/* The profile of a class; the net system load profile for a class we have no profile for. */
const struct profile *profile_find(int code)
{
    const struct profile *pf = lookup(code);

    return pf != NULL ? pf : lookup(PROFILE_NSLP);
}

/*
 * The weight of the days [from, to) under profile pf: each day counts with
 * its month's relative use.  A null profile is flat, each day counting 1.
 */
double profile_weight(const struct profile *pf, int from, int to)
{
    double w = 0.0;
    int day = from;

    if (pf == NULL)
        return to > from ? (double)(to - from) : 0.0;
    while (day < to) {
        int y, m, d, next;

        date_to_ymd(day, &y, &m, &d);
        next = date_from_ymd(y, m, 1) + date_month_days(y, m);
        if (next > to)
            next = to;
        w += pf->month[m - 1] * (next - day);
        day = next;
    }
    return w;
}
