#include "estimate.h"
#include "date.h"
#include "profile.h"

#include <math.h>

#define INTERP_MAX_DAYS 120     /* interpolate only between reads this close */
#define SEASON_WINDOW 20        /* last year's reads may be this far off */
#define RECENT_DAYS 100
#define CL_TYPICAL_DAILY 5.5    /* kWh/day for an off-peak hot water system */

/* Average daily use over the same stretch of last year. */
static int last_year_daily(const struct hist *h, int base_day, int day, double *daily)
{
    int a = hist_nearest_actual(h, base_day - 365, SEASON_WINDOW);
    int b = hist_nearest_actual(h, day - 365, SEASON_WINDOW);
    double kwh;

    if (a < 0 || b < 0 || h->r[b].day - h->r[a].day < 14)
        return -1;
    kwh = reg_advance(h->r[a].value, h->r[b].value, h->wrap);
    if (kwh < 0)
        return -1;
    *daily = kwh / (h->r[b].day - h->r[a].day);
    return 0;
}

/*
 * The load profile a register's use follows: the controlled load profile
 * for a controlled load register, the meter's profile for the import
 * registers.  Exports have no profile (NULL, flat).
 */
static const struct profile *register_profile(const struct hist *h)
{
    switch (h->reg) {
    case REG_CL:
        return profile_find(PROFILE_CLP);
    case REG_EX:
        return NULL;
    }
    return meter_profile(h->meter);
}

/*
 * Use per profile day between the oldest actual read of the last
 * RECENT_DAYS and read base.
 */
static int recent_rate(const struct hist *h, int base, const struct profile *pf, double *rate)
{
    int i, oldest = -1;
    double kwh;

    for (i = base - 1; i >= 0 && h->r[i].day >= h->r[base].day - RECENT_DAYS; i--)
        if (read_is_actual(&h->r[i]))
            oldest = i;
    if (oldest < 0)
        return -1;
    kwh = reg_advance(h->r[oldest].value, h->r[base].value, h->wrap);
    if (kwh < 0)
        return -1;
    *rate = kwh / profile_weight(pf, h->r[oldest].day, h->r[base].day);
    return 0;
}

static double typical_daily(const struct hist *h, const struct region *rg, int day)
{
    double d = region_typical(rg, day);

    switch (h->reg) {
    case REG_E1:
        return d;
    case REG_PK:
    case REG_SH:
    case REG_OP:
        return d * rg->tou_share[date_month(day) - 1][h->reg - REG_PK];
    case REG_CL:
        return CL_TYPICAL_DAILY;
    }
    return 0.0;     /* no export assumed without a history */
}

/*
 * Estimate the register value on a day without an actual read.  Returns -1
 * if there is no earlier actual read to start from.
 *
 * Between two actual reads, and from the recent average, the use is spread
 * over the days by the register's load profile; last year's use and the
 * regional typical use already follow the season and are spread evenly.
 */
int estimate_at(const struct hist *h, const struct region *rg, int day, struct estimate *e)
{
    const struct profile *pf = NULL;
    int a = hist_prev_actual(h, day);
    int b = hist_next_actual(h, day);
    double rate = 0.0, kwh, v;

    if (a < 0)
        return -1;
    e->base_day = h->r[a].day;
    e->basis = EST_NONE;
    if (b >= 0 && h->r[b].day - e->base_day <= INTERP_MAX_DAYS) {
        double span = reg_advance(h->r[a].value, h->r[b].value, h->wrap);

        if (span >= 0) {
            pf = register_profile(h);
            rate = span / profile_weight(pf, e->base_day, h->r[b].day);
            e->basis = EST_INTERP;
        }
    }
    if (e->basis == EST_NONE) {
        const struct profile *rp = register_profile(h);

        if (last_year_daily(h, e->base_day, day, &rate) == 0) {
            pf = NULL;
            e->basis = EST_LASTYEAR;
        } else if (recent_rate(h, a, rp, &rate) == 0) {
            pf = rp;
            e->basis = EST_RECENT;
        } else {
            pf = NULL;
            rate = typical_daily(h, rg, day);
            e->basis = EST_TYPICAL;
        }
    }
    kwh = rate * profile_weight(pf, e->base_day, day);
    e->daily = kwh / (day - e->base_day);
    v = floor(h->r[a].value + kwh + 0.5);
    e->value = fmod(v, h->wrap);
    return 0;
}

const char *est_basis_name(int basis)
{
    static const char *const names[EST_NBASIS] = {
        "none", "interpolated", "same period last year", "recent average", "regional typical",
    };

    return basis >= 0 && basis < EST_NBASIS ? names[basis] : "?";
}
