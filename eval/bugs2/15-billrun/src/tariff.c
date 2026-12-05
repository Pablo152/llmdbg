#include "tariff.h"

#include <limits.h>
#include <string.h>

/* Accounts come in runs on the same tariff; remember the last lookup. */
static const struct tariff *last_tariff;

const struct tariff *tariff_find(const char *code)
{
    int i;

    if (last_tariff != NULL && strcmp(last_tariff->code, code) == 0)
        return last_tariff;
    for (i = 0; i < tariff_count; i++) {
        if (strcmp(tariff_table[i].code, code) == 0) {
            last_tariff = &tariff_table[i];
            return last_tariff;
        }
    }
    return NULL;
}

const struct tariff_epoch *tariff_epoch_at(const struct tariff *t, int day)
{
    int i;

    for (i = t->nep - 1; i >= 0; i--)
        if (t->ep[i].start <= day)
            return &t->ep[i];
    return NULL;
}

/*
 * Split period p at the tariff's price changes: the epoch in force on the
 * first day, then every epoch that starts during the period.  Returns the
 * number of parts, or -1 if the period starts before the first epoch or
 * needs more than max parts.
 */
int tariff_parts(const struct tariff *t, const struct period *p, struct epoch_part *parts, int max)
{
    int i, n = 0;

    if (t->nep == 0)
        return -1;
    for (i = t->nep - 1; i > 0 && t->ep[i].start > p->from; i--)
        ;
    if (t->ep[i].start > p->from)
        return -1;
    for (; i < t->nep && t->ep[i].start < p->to; i++) {
        int end = i + 1 < t->nep ? t->ep[i + 1].start : INT_MAX;
        struct cover c;

        if (n == max)
            return -1;
        parts[n].ep = &t->ep[i];
        parts[n].days = period_cover(p, t->ep[i].start, end, &c);
        parts[n].from = c.from;
        parts[n].to = c.to;
        parts[n].weight = c.share;
        n++;
    }
    return n;
}

const char *tariff_kind_name(int kind)
{
    switch (kind) {
    case TK_FLAT:
        return "single rate";
    case TK_BLOCK:
        return "inclining block";
    case TK_TOU:
        return "time of use";
    }
    return "?";
}
