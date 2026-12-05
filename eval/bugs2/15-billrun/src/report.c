#include "report.h"
#include "audit.h"
#include "cardreg.h"
#include "concession.h"
#include "date.h"
#include "diag.h"
#include "estimate.h"
#include "feedin.h"
#include "profile.h"
#include "region.h"
#include "tariff.h"

#include <stdlib.h>
#include <string.h>

#define VERSION "2.3"

static const char *const month_names[12] = {
    "January", "February", "March", "April", "May", "June",
    "July", "August", "September", "October", "November", "December",
};

static int by_route(const void *x, const void *y)
{
    const struct bill *a = *(const struct bill *const *)x;
    const struct bill *b = *(const struct bill *const *)y;
    int c = strcmp(a->acct->route, b->acct->route);

    return c != 0 ? c : strcmp(a->acct->id, b->acct->id);
}

static const char *money(cents_t c, char *buf)
{
    return money_format(c, buf, MONEY_BUFSZ);
}

/* Read-quality flags shown in the last column of the register. */
static void quality(const struct bill *b, char *q)
{
    int k = 0;

    if (b->estimated)
        q[k++] = 'E';
    if (b->apportioned)
        q[k++] = 'P';
    if (b->from_type == 'I')
        q[k++] = 'I';
    q[k] = '\0';
}

static void print_header(FILE *out, const struct run *r, const struct report_opts *o)
{
    char d[DATE_BUFSZ];

    fprintf(out, "billrun %s -- billing register, cycle %s %d\n", VERSION,
            month_names[r->cycle_m - 1], r->cycle_y);
    fprintf(out, "price sheet:          %s\n", tariff_sheet);
    fprintf(out, "concession register:  %s (%d cards)\n", cardreg_extract, cardreg_count);
    fprintf(out, "load profiles:        %s (%d classes)\n", profile_source, profile_count);
    fprintf(out, "accounts:             %s, %d accounts, %d processed\n", o->accounts_path,
            r->accounts->n, r->nbills);
    fprintf(out, "meter reads:          %s", o->reads_path);
    if (r->reads->agent != 0)
        fprintf(out, " from agent %u", r->reads->agent);
    if (r->reads->created != 0)
        fprintf(out, ", written %s", date_format(r->reads->created, d));
    fprintf(out, ", %d meters\n", r->reads->nmeters);
    fprintf(out, "                      %ld reads on %d registers, "
            "%ld network estimates (not used as period ends)\n",
            r->reads->nreads, r->reads->n, r->reads->network_est);
    fprintf(out, "\n");
}

static void print_register(FILE *out, struct bill **sorted, int n)
{
    char d1[DATE_BUFSZ], d2[DATE_BUFSZ];
    char m[9][MONEY_BUFSZ];
    char q[4];
    int i;

    fprintf(out, "%-5s %-8s %-2s %-3s  %-10s %-10s %4s %9s %10s %8s %7s %6s %8s %8s %8s %10s  %s\n",
            "Route", "Account", "Tf", "Reg", "From", "To", "Days", "kWh", "Energy", "Supply",
            "Levy", "Green", "Conc", "Feed-in", "GST", "Total", "Q");
    for (i = 0; i < n; i++) {
        const struct bill *b = sorted[i];
        const struct account *a = b->acct;

        if (b->status != EX_NONE)
            continue;
        quality(b, q);
        fprintf(out, "%-5s %-8s %-2s %-3s  %-10s %-10s %4d %9.1f %10s %8s %7s %6s %8s %8s %8s %10s%s%s\n",
                a->route, a->id, a->tariff, a->region,
                date_format(b->from, d1), date_format(b->to, d2), b->days, b->kwh,
                money(b->energy + b->cl, m[0]), money(b->supply, m[1]), money(b->levy, m[2]),
                money(b->green, m[3]), money(-b->conc, m[4]), money(-b->feedin, m[5]),
                money(b->gst, m[6]), money(b->total, m[7]), *q ? "  " : "", q);
    }
    fprintf(out, "\nQ: E = estimated read at either end, P = time-of-use split from the regional profile,\n"
                 "   I = first bill (connected during the period)\n\n");
}

static void print_tariffs(FILE *out, const struct stats *s)
{
    char m[3][MONEY_BUFSZ];
    int i;

    fprintf(out, "Totals by tariff\n");
    fprintf(out, "  %-6s %-34s %8s %12s %14s %13s %14s\n", "Tariff", "Name", "Accounts", "kWh",
            "Usage", "Supply", "Total");
    for (i = 0; i < STATS_TARIFFS; i++) {
        const struct tariff_tally *tt = &s->tariff[i];
        const char *code = i < tariff_count && i < STATS_TARIFFS - 1 ? tariff_table[i].code : "other";
        const char *name = i < tariff_count && i < STATS_TARIFFS - 1 ? tariff_table[i].name : "";

        if (tt->n == 0)
            continue;
        fprintf(out, "  %-6s %-34s %8d %12.1f %14s %13s %14s\n", code, name, tt->n, tt->kwh,
                money(tt->usage, m[0]), money(tt->supply, m[1]), money(tt->total, m[2]));
    }
    fprintf(out, "\n");
}

static void print_regions(FILE *out, const struct stats *s)
{
    char m[MONEY_BUFSZ];
    int i;

    fprintf(out, "Environmental levy by network region\n");
    fprintf(out, "  %-6s %-24s %8s %12s %12s\n", "Region", "Name", "Accounts", "kWh", "Levy");
    for (i = 0; i < STATS_REGIONS; i++) {
        const struct region_tally *rt = &s->region[i];
        const char *code = i < region_count && i < STATS_REGIONS - 1 ? region_table[i].code : "other";
        const char *name = i < region_count && i < STATS_REGIONS - 1 ? region_table[i].name : "";

        if (rt->n == 0)
            continue;
        fprintf(out, "  %-6s %-24s %8d %12.1f %12s\n", code, name, rt->n, rt->kwh,
                money(rt->levy, m));
    }
    fprintf(out, "\n");
}

static void print_concessions(FILE *out, const struct stats *s)
{
    char m[MONEY_BUFSZ];
    int i;

    fprintf(out, "Concessions\n");
    fprintf(out, "  %-4s %-22s %8s %8s %8s %12s\n", "Type", "Name", "Accounts", "Granted",
            "Days", "Amount");
    for (i = CONC_NONE + 1; i < CONC_NCODES; i++) {
        const struct conc_type *ty = conc_type_get(i);
        const struct conc_tally *ct = &s->conc[i];

        fprintf(out, "  %-4s %-22s %8d %8d %8ld %12s\n", ty->tag, ty->name, ct->accounts,
                ct->granted, ct->days, money(ct->amount, m));
    }
    fprintf(out, "  card checks:");
    for (i = CV_OK; i < CV_NSTATUS; i++)
        fprintf(out, "%s %s %d", i == CV_OK ? "" : ",", cover_status_name(i), s->cover[i]);
    fprintf(out, "\n  renewal reminders due: %d\n\n", s->renewals);
}

static void print_feedin(FILE *out, const struct stats *s)
{
    char m[MONEY_BUFSZ];
    int i;

    fprintf(out, "Solar feed-in\n");
    fprintf(out, "  %-4s %-30s %8s %12s %12s\n", "Plan", "Name", "Accounts", "Export kWh", "Credit");
    for (i = FIT_NONE + 1; i < FIT_NCODES; i++) {
        const struct fit_plan *pl = fit_plan_get(i);

        fprintf(out, "  %-4s %-30s %8d %12.1f %12s\n", pl->tag, pl->name, s->fit[i].n,
                s->fit[i].kwh, money(s->fit[i].credit, m));
    }
    fprintf(out, "\n");
}

static void print_reads(FILE *out, const struct stats *s)
{
    int i;

    fprintf(out, "Read quality\n");
    fprintf(out, "  billed on actual reads:   %d\n", s->actual);
    fprintf(out, "  billed with an estimate:  %d\n", s->estimated);
    for (i = EST_INTERP; i < EST_NBASIS; i++)
        fprintf(out, "    closing read %-22s %d\n", est_basis_name(i), s->est_basis[i]);
    fprintf(out, "    opening read only            %d\n", s->est_basis[EST_NONE]);
    fprintf(out, "    on remotely read meters      %d\n", s->remote_est);
    fprintf(out, "  time-of-use split from profile: %d\n", s->apportioned);
    fprintf(out, "  first bills:              %d\n\n", s->first_bills);

    fprintf(out, "Average daily use (kWh/day)\n ");
    for (i = 0; i < NBANDS; i++) {
        char label[16];

        if (i == NBANDS - 1)
            snprintf(label, sizeof label, ">=%g", stats_band_limit[i - 1]);
        else
            snprintf(label, sizeof label, "<%g", stats_band_limit[i]);
        fprintf(out, " %7s", label);
    }
    fprintf(out, "\n ");
    for (i = 0; i < NBANDS; i++)
        fprintf(out, " %7d", s->band[i]);
    fprintf(out, "\n");
    if (s->max_daily_acct != NULL)
        fprintf(out, "  highest: %s, %.1f kWh/day\n", s->max_daily_acct->id, s->max_daily);
    fprintf(out, "\n");
}

static void print_exceptions(FILE *out, struct bill **sorted, int n)
{
    int i, any = 0;

    fprintf(out, "Not billed\n");
    for (i = 0; i < n; i++) {
        const struct bill *b = sorted[i];

        if (b->status == EX_NONE)
            continue;
        fprintf(out, "  %-5s %-8s %-9s %s\n", b->acct->route, b->acct->id, b->acct->meter,
                exception_text(b->status));
        any = 1;
    }
    if (!any)
        fprintf(out, "  none\n");
    fprintf(out, "\n");

    any = 0;
    fprintf(out, "Concession cards for follow-up\n");
    for (i = 0; i < n; i++) {
        const struct bill *b = sorted[i];

        if (b->conc_status != CV_UNKNOWN && b->conc_status != CV_CANCELLED)
            continue;
        fprintf(out, "  %-5s %-8s %-4s %-20s %s\n", b->acct->route, b->acct->id,
                conc_type_get(b->acct->conc)->tag, b->acct->card,
                cover_status_name(b->conc_status));
        any = 1;
    }
    if (!any)
        fprintf(out, "  none\n");
    fprintf(out, "\n");
}

static int hold_by_route(const void *x, const void *y)
{
    const struct hold *a = x, *b = y;

    return by_route(&a->bill, &b->bill);
}

static void print_holds(FILE *out, const struct audit *au)
{
    char m[MONEY_BUFSZ], d[DATE_BUFSZ];
    struct hold *v;
    int i;

    fprintf(out, "Bills held for review (%d of %d checked, %d compared with last year)\n",
            au->n, au->checked, au->compared);
    if (au->n == 0) {
        fprintf(out, "  none\n\n");
        return;
    }
    v = malloc((size_t)au->n * sizeof *v);
    if (v == NULL)
        diag_fatal("out of memory");
    memcpy(v, au->v, (size_t)au->n * sizeof *v);
    qsort(v, (size_t)au->n, sizeof *v, hold_by_route);
    for (i = 0; i < au->n; i++) {
        const struct hold *h = &v[i];
        const struct bill *b = h->bill;

        fprintf(out, "  %-5s %-8s %10s  %s", b->acct->route, b->acct->id,
                money(b->total, m), hold_reason_text(h->reason));
        switch (h->reason) {
        case HOLD_HIGH_USE:
        case HOLD_LOW_USE:
            fprintf(out, ": %.1f kWh/day, last year %.1f", h->daily, h->last_year);
            break;
        case HOLD_OLD_READ:
            fprintf(out, ": last actual read %s", date_format(h->last_actual, d));
            break;
        }
        fprintf(out, "\n");
    }
    fprintf(out, "\n");
    free(v);
}

static void print_control(FILE *out, const struct stats *s)
{
    char m[10][MONEY_BUFSZ];
    cents_t sum = s->energy + s->cl + s->supply + s->levy + s->green - s->concession + s->gst - s->feedin;

    fprintf(out, "Control totals (%d bills)\n", s->billed);
    fprintf(out, "  usage %s  controlled load %s  supply %s  levy %s  GreenPower %s\n",
            money(s->energy, m[0]), money(s->cl, m[1]), money(s->supply, m[2]),
            money(s->levy, m[3]), money(s->green, m[4]));
    fprintf(out, "  concessions %s  GST %s  feed-in %s\n",
            money(-s->concession, m[5]), money(s->gst, m[6]), money(-s->feedin, m[7]));
    fprintf(out, "  components %s, bill totals %s: %s\n", money(sum, m[8]), money(s->total, m[9]),
            sum == s->total ? "agree" : "DO NOT AGREE");
    fprintf(out, "  consumption %.1f kWh, export %.1f kWh\n", s->kwh, s->export_kwh);
}

void report_print(FILE *out, const struct run *r, const struct report_opts *o)
{
    const struct stats *s = &r->stats;
    struct bill **sorted;
    int i;

    sorted = malloc((size_t)(r->nbills > 0 ? r->nbills : 1) * sizeof *sorted);
    if (sorted == NULL)
        diag_fatal("out of memory");
    for (i = 0; i < r->nbills; i++)
        sorted[i] = &r->bills[i];
    qsort(sorted, (size_t)r->nbills, sizeof *sorted, by_route);

    print_header(out, r, o);
    fprintf(out, "%d bills, %d accounts not billed\n\n", s->billed, s->not_billed);
    if (!o->summary_only)
        print_register(out, sorted, r->nbills);
    print_tariffs(out, s);
    print_regions(out, s);
    print_concessions(out, s);
    print_feedin(out, s);
    print_reads(out, s);
    print_exceptions(out, sorted, r->nbills);
    print_holds(out, &r->audit);
    print_control(out, s);
    free(sorted);
}
