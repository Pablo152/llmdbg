#include "report.h"

#include <stdlib.h>
#include <string.h>

struct cat_total {
    const char *name;
    long cents;
    int count;
};

static int by_amount(const void *pa, const void *pb)
{
    const struct cat_total *a = pa, *b = pb;
    long ma = labs(a->cents), mb = labs(b->cents);
    if (ma != mb)
        return ma < mb ? 1 : -1;
    return strcmp(a->name, b->name);
}

static void fit(char *dst, size_t n, const char *src)
{
    size_t len = strlen(src);
    if (len < n) {
        memcpy(dst, src, len + 1);
        return;
    }
    memcpy(dst, src, n - 4);
    memcpy(dst + n - 4, "...", 4);
}

static void print_categories(FILE *out, const struct txn *v, int n, const struct numfmt *nf)
{
    struct cat_total *ct = calloc((size_t)n + 1, sizeof *ct);
    int nct = 0, i, k;
    char amt[32];

    if (!ct)
        return;
    for (i = 0; i < n; i++) {
        for (k = 0; k < nct; k++)
            if (strcmp(ct[k].name, v[i].category) == 0)
                break;
        if (k == nct) {
            ct[nct].name = v[i].category;
            nct++;
        }
        ct[k].cents += v[i].cents;
        ct[k].count++;
    }
    qsort(ct, (size_t)nct, sizeof *ct, by_amount);
    fprintf(out, "\nBy category\n");
    for (k = 0; k < nct; k++) {
        money_format(ct[k].cents, nf, amt, sizeof amt);
        fprintf(out, "  %-24s %14s %5d\n", ct[k].name, amt, ct[k].count);
    }
    free(ct);
}

void report_statement(FILE *out, const struct book *b, const struct report_opts *o)
{
    struct date from = month_first_day(o->month), to = month_next(o->month);
    long sfrom = date_serial(from), sto = date_serial(to);
    long bal, credits = 0, debits = 0;
    int first, n, i;
    char d1[16], d2[16], amt[32], bals[32], desc[44];

    date_format(from, d1, sizeof d1);
    date_format(to, d2, sizeof d2);

    bal = book_balance_before(b, sfrom);
    n = book_range(b, sfrom, sto, &first);

    fprintf(out, "Statement  %s (%s)\n", b->account, b->currency[0] ? b->currency : "---");
    fprintf(out, "Period     %s %d (%s .. before %s)\n\n", month_name(o->month % 100),
            o->month / 100, d1, d2);
    fprintf(out, "%-10s  %-42s %12s %14s\n", "Date", "Description", "Amount", "Balance");
    money_format(bal, o->num, bals, sizeof bals);
    fprintf(out, "%-10s  %-42s %12s %14s\n", "", "Opening balance", "", bals);

    for (i = first; i < first + n; i++) {
        const struct txn *t = &b->v[i];
        bal += t->cents;
        if (t->cents >= 0)
            credits += t->cents;
        else
            debits += t->cents;
        date_format(t->date, d1, sizeof d1);
        fit(desc, sizeof desc, t->desc);
        money_format(t->cents, o->num, amt, sizeof amt);
        money_format(bal, o->num, bals, sizeof bals);
        if (o->show_refs && t->ref[0])
            fprintf(out, "%-10s  %-42s %12s %14s  %s\n", d1, desc, amt, bals, t->ref);
        else
            fprintf(out, "%-10s  %-42s %12s %14s\n", d1, desc, amt, bals);
    }

    money_format(bal, o->num, bals, sizeof bals);
    fprintf(out, "%-10s  %-42s %12s %14s\n", "", "Closing balance", "", bals);
    money_format(credits, o->num, amt, sizeof amt);
    fprintf(out, "\nTransactions: %d   Credits: %s", n, amt);
    money_format(debits, o->num, amt, sizeof amt);
    fprintf(out, "   Debits: %s\n", amt);

    if (o->by_category)
        print_categories(out, b->v + first, n, o->num);
}
