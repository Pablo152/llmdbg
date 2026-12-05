#include "import.h"

#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const struct profile profiles[] = {
    {"de", ';', DATE_DMY, {',', '.'}},
    {"ch", ';', DATE_DMY, {'.', '\''}},
    {"uk", ',', DATE_DMY, {'.', ','}},
    {"us", ',', DATE_MDY, {'.', ','}},
    {"iso", ',', DATE_ISO, {'.', 0}},
};

const struct profile *profile_find(const char *name)
{
    size_t i;
    for (i = 0; i < sizeof profiles / sizeof profiles[0]; i++)
        if (strcmp(profiles[i].name, name) == 0)
            return &profiles[i];
    return NULL;
}

static int header_is(const char *h, const char *const *names)
{
    for (; *names; names++)
        if (strcasecmp(h, *names) == 0)
            return 1;
    return 0;
}

static const char *const date_names[] = {
    "date", "booking date", "buchungstag", "transaction date", "posted", NULL};
static const char *const desc_names[] = {
    "description", "payee", "details", "text", "verwendungszweck", "memo", NULL};
static const char *const amount_names[] = {"amount", "betrag", "value", NULL};
static const char *const debit_names[] = {"debit", "withdrawal", "soll", "paid out", NULL};
static const char *const credit_names[] = {"credit", "deposit", "haben", "paid in", NULL};
static const char *const currency_names[] = {"currency", "waehrung", "ccy", NULL};
static const char *const ref_names[] = {"reference", "ref", "id", "transaction id", NULL};
static const char *const balance_names[] = {"balance", "saldo", "running balance", NULL};

int importer_start(struct importer *im, const struct profile *prof, struct ruleset *rules,
                   const char *path, const struct csv_row *header)
{
    int i;

    memset(im, 0, sizeof *im);
    im->prof = prof;
    im->rules = rules;
    im->path = path;
    im->col_date = im->col_desc = im->col_amount = -1;
    im->col_debit = im->col_credit = im->col_currency = -1;
    im->col_ref = im->col_balance = -1;

    for (i = 0; i < header->nf; i++) {
        const char *h = header->f[i];
        while (*h == ' ')
            h++;
        if (im->col_date < 0 && header_is(h, date_names))
            im->col_date = i;
        else if (im->col_desc < 0 && header_is(h, desc_names))
            im->col_desc = i;
        else if (im->col_amount < 0 && header_is(h, amount_names))
            im->col_amount = i;
        else if (im->col_debit < 0 && header_is(h, debit_names))
            im->col_debit = i;
        else if (im->col_credit < 0 && header_is(h, credit_names))
            im->col_credit = i;
        else if (im->col_currency < 0 && header_is(h, currency_names))
            im->col_currency = i;
        else if (im->col_ref < 0 && header_is(h, ref_names))
            im->col_ref = i;
        else if (im->col_balance < 0 && header_is(h, balance_names))
            im->col_balance = i;
    }
    if (im->col_date < 0 || im->col_desc < 0) {
        fprintf(stderr, "%s: no date or description column in header\n", path);
        return -1;
    }
    if (im->col_amount < 0 && (im->col_debit < 0 || im->col_credit < 0)) {
        fprintf(stderr, "%s: need an amount column or debit and credit columns\n", path);
        return -1;
    }
    return 0;
}

static void clean_text(char *dst, size_t n, const char *src)
{
    size_t o = 0;
    int space = 0;

    while (*src == ' ')
        src++;
    for (; *src && o + 1 < n; src++) {
        if (isspace((unsigned char)*src)) {
            space = 1;
            continue;
        }
        if (space && o > 0)
            dst[o++] = ' ';
        space = 0;
        if (o + 1 < n)
            dst[o++] = *src;
    }
    dst[o] = '\0';
}

static int row_amount(const struct importer *im, const struct csv_row *row, long *cents)
{
    const struct numfmt *nf = &im->prof->num;
    long d = 0, c = 0;

    if (im->col_amount >= 0)
        return money_parse(csv_field(row, im->col_amount), nf, cents);

    if (*csv_field(row, im->col_debit) && money_parse(csv_field(row, im->col_debit), nf, &d) < 0)
        return -1;
    if (*csv_field(row, im->col_credit) && money_parse(csv_field(row, im->col_credit), nf, &c) < 0)
        return -1;
    /* Debit columns are printed either signed or unsigned. */
    if (d > 0)
        d = -d;
    *cents = c + d;
    return 0;
}

static void row_error(struct importer *im, const struct csv_row *row, const char *what,
                      const char *text)
{
    fprintf(stderr, "%s:%d: %s '%s'\n", im->path, row->line, what, text);
    im->errors++;
}

int importer_add_row(struct importer *im, struct book *b, const struct csv_row *row)
{
    struct date when;
    struct txn *t;
    const char *ds, *cur;
    long cents;

    ds = csv_field(row, im->col_date);
    while (*ds == ' ')
        ds++;
    if (*ds != '\0') {
        when = date_parse(ds, im->prof->date_style);
        if (!date_ok(when)) {
            row_error(im, row, "bad date", ds);
            return -1;
        }
    } else if (im->rows_done == 0) {
        row_error(im, row, "first row has no date", "");
        return -1;
    }

    if (row_amount(im, row, &cents) < 0) {
        const char *a = im->col_amount >= 0 ? csv_field(row, im->col_amount)
                                            : csv_field(row, im->col_debit);
        row_error(im, row, "bad amount", a);
        return -1;
    }

    if (im->col_currency >= 0) {
        cur = csv_field(row, im->col_currency);
        if (*cur && b->currency[0] && strcmp(cur, b->currency) != 0) {
            row_error(im, row, "currency differs from account", cur);
            return -1;
        }
        if (*cur && !b->currency[0])
            snprintf(b->currency, sizeof b->currency, "%s", cur);
    }

    if (im->rows_done == 0 && im->col_balance >= 0) {
        long bal;
        if (money_parse(csv_field(row, im->col_balance), &im->prof->num, &bal) == 0)
            b->opening = bal - cents;
    }

    t = book_append(b);
    if (!t)
        return -1;
    t->date = when;
    t->cents = cents;
    t->src_line = row->line;
    clean_text(t->desc, sizeof t->desc, csv_field(row, im->col_desc));
    if (im->col_ref >= 0)
        clean_text(t->ref, sizeof t->ref, csv_field(row, im->col_ref));
    t->category = rules_match(im->rules, t->desc, cents);
    im->rows_done++;
    return 0;
}

void importer_finish(struct importer *im, struct book *b)
{
    int i;
    (void)im;
    for (i = 0; i < b->n; i++)
        b->v[i].serial = date_serial(b->v[i].date);
    book_sort(b);
}
