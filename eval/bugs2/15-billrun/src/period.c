#include "period.h"
#include "date.h"

#include <stddef.h>

/* The register whose reads fix the period: general import, else peak. */
static const struct hist *primary_hist(const struct readbook *rb, const char *meter)
{
    const struct hist *h = reads_hist(rb, meter, REG_E1);

    if (h == NULL)
        h = reads_hist(rb, meter, REG_PK);
    return h;
}

/* The actual read nearest the scheduled day, else the scheduled day itself. */
static void boundary(const struct hist *h, int sched, int *day, char *type)
{
    int i = hist_nearest_actual(h, sched, READ_WINDOW);

    if (i >= 0) {
        *day = h->r[i].day;
        *type = h->r[i].type;
    } else {
        *day = sched;
        *type = 'X';
    }
}

/*
 * The period of cycle (cycle_y, cycle_m) runs from the read that closed the
 * previous cycle to the read that closes this one.  Both are found the same
 * way, so consecutive bills join up without gaps.
 */
int period_for(const struct readbook *rb, const struct account *a, int cycle_y, int cycle_m,
               struct period *p)
{
    const struct hist *h = primary_hist(rb, a->meter);
    int py = cycle_y, pm = cycle_m;
    int first;

    if (h == NULL)
        return PERIOD_NO_READS;
    first = hist_first_actual(h);
    if (first < 0)
        return PERIOD_NO_READS;

    date_month_step(&py, &pm, -1);
    p->sched_to = date_in_month(cycle_y, cycle_m, a->read_day);
    p->sched_from = date_in_month(py, pm, a->read_day);
    boundary(h, p->sched_to, &p->to, &p->to_type);
    boundary(h, p->sched_from, &p->from, &p->from_type);

    if (h->r[first].day >= p->to)
        return PERIOD_NOT_STARTED;
    if (h->r[first].day > p->from) {
        /* connected during the period: bill from the first read */
        p->from = h->r[first].day;
        p->from_type = 'I';
    }
    p->days = p->to - p->from;
    if (p->days < MIN_PERIOD_DAYS)
        return PERIOD_SHORT;
    return PERIOD_OK;
}

/*
 * The part of p that lies in [from, to), in *c (no days if they do not
 * overlap).  Returns the number of days.
 */
int period_cover(const struct period *p, int from, int to, struct cover *c)
{
    int lo = from > p->from ? from : p->from;
    int hi = to < p->to ? to : p->to;

    if (hi < lo)
        hi = lo;
    c->from = lo;
    c->to = hi;
    c->days = hi - lo;
    c->share = (double)c->days / p->days;
    return c->days;
}
