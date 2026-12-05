#include "audit.h"
#include "diag.h"
#include "tariff.h"

#include <stdlib.h>
#include <string.h>

#define HIGH_RATIO 2.5          /* hold if use per day is this many times last year's */
#define LOW_RATIO 0.25
#define MIN_COMPARABLE 1.0      /* kWh/day last year below which no comparison is made */
#define LY_WINDOW 20            /* last year's reads may be this many days off */
#define OLD_READ_DAYS 100
#define HIGH_TOTAL_HOME 1500.00
#define HIGH_TOTAL_BUSINESS 9000.00

void audit_init(struct audit *au)
{
    memset(au, 0, sizeof *au);
}

void audit_free(struct audit *au)
{
    free(au->v);
    memset(au, 0, sizeof *au);
}

static void hold(struct audit *au, const struct bill *b, int reason, double daily,
                 double last_year, int last_actual)
{
    struct hold *h;

    if (au->n == au->cap) {
        int cap = au->cap ? au->cap * 2 : 32;
        struct hold *v = realloc(au->v, (size_t)cap * sizeof *v);

        if (v == NULL)
            diag_fatal("out of memory");
        au->v = v;
        au->cap = cap;
    }
    h = &au->v[au->n++];
    h->bill = b;
    h->reason = reason;
    h->daily = daily;
    h->last_year = last_year;
    h->last_actual = last_actual;
    au->by_reason[reason]++;
}

/* The register the period was measured on. */
static const struct hist *main_register(const struct readbook *rb, const char *meter)
{
    const struct hist *h = reads_hist(rb, meter, REG_E1);

    return h != NULL ? h : reads_hist(rb, meter, REG_PK);
}

/*
 * Average daily use over the same dates a year earlier, from actual reads
 * of every import register.  Returns 0 if a register has no reads close
 * enough to those dates.
 */
static double last_year_daily(const struct readbook *rb, const struct bill *b)
{
    double kwh = 0.0;
    int span = 0, reg;

    for (reg = REG_E1; reg <= REG_CL; reg++) {
        const struct hist *h = reads_hist(rb, b->acct->meter, reg);
        int i, j;
        double d;

        if (h == NULL)
            continue;
        i = hist_nearest_actual(h, b->from - 365, LY_WINDOW);
        j = hist_nearest_actual(h, b->to - 365, LY_WINDOW);
        if (i < 0 || j < 0 || h->r[j].day - h->r[i].day < 14)
            return 0.0;
        d = reg_advance(h->r[i].value, h->r[j].value, h->wrap);
        if (d < 0)
            return 0.0;
        if (span == 0)
            span = h->r[j].day - h->r[i].day;
        kwh += d;
    }
    return span > 0 ? kwh / span : 0.0;
}

void audit_bill(struct audit *au, const struct readbook *rb, const struct bill *b)
{
    const struct account *a = b->acct;
    const struct tariff *t;
    const struct hist *h;
    double daily, ly = 0.0;
    int last = 0, k;

    if (b->status != EX_NONE)
        return;
    au->checked++;
    daily = b->kwh / b->days;

    h = main_register(rb, a->meter);
    if (h != NULL) {
        k = hist_prev_actual(h, b->to + 1);
        if (k >= 0)
            last = h->r[k].day;
    }
    ly = last_year_daily(rb, b);

    if (b->total < 0) {
        hold(au, b, HOLD_CREDIT, daily, ly, last);
        return;
    }
    t = tariff_find(a->tariff);
    if (money_dollars(b->total) > (t != NULL && t->business ? HIGH_TOTAL_BUSINESS : HIGH_TOTAL_HOME)) {
        hold(au, b, HOLD_HIGH_TOTAL, daily, ly, last);
        return;
    }
    if (b->estimated && last > 0 && b->to - last > OLD_READ_DAYS) {
        hold(au, b, HOLD_OLD_READ, daily, ly, last);
        return;
    }
    if (ly >= MIN_COMPARABLE) {
        au->compared++;
        if (daily > ly * HIGH_RATIO)
            hold(au, b, HOLD_HIGH_USE, daily, ly, last);
        else if (daily < ly * LOW_RATIO)
            hold(au, b, HOLD_LOW_USE, daily, ly, last);
    }
}

const char *hold_reason_text(int reason)
{
    static const char *const text[HOLD_NREASONS] = {
        "",
        "use far above last year",
        "use far below last year",
        "bill in credit",
        "unusually high total",
        "estimated, no recent actual read",
    };

    return reason >= 0 && reason < HOLD_NREASONS ? text[reason] : "?";
}
