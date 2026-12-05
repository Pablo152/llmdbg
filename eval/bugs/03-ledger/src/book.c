#include "book.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void book_init(struct book *b, const char *account)
{
    memset(b, 0, sizeof *b);
    snprintf(b->account, sizeof b->account, "%s", account);
}

void book_free(struct book *b)
{
    free(b->v);
    memset(b, 0, sizeof *b);
}

struct txn *book_append(struct book *b)
{
    struct txn *t;
    if (b->n == b->cap) {
        int ncap = b->cap ? b->cap * 2 : 128;
        struct txn *nv = realloc(b->v, (size_t)ncap * sizeof *nv);
        if (!nv)
            return NULL;
        b->v = nv;
        b->cap = ncap;
    }
    t = &b->v[b->n];
    memset(t, 0, sizeof *t);
    t->seq = b->n++;
    return t;
}

static int by_date(const void *pa, const void *pb)
{
    const struct txn *a = pa, *b = pb;
    if (a->serial != b->serial)
        return a->serial < b->serial ? -1 : 1;
    return (a->seq > b->seq) - (a->seq < b->seq);
}

void book_sort(struct book *b)
{
    qsort(b->v, (size_t)b->n, sizeof *b->v, by_date);
}

long book_balance_before(const struct book *b, long serial)
{
    long bal = b->opening;
    int i;
    for (i = 0; i < b->n && b->v[i].serial < serial; i++)
        bal += b->v[i].cents;
    return bal;
}

/* Finds the sorted index range [first, first+count) with from <= serial < to. */
int book_range(const struct book *b, long from, long to, int *first)
{
    int i = 0, n = 0;
    while (i < b->n && b->v[i].serial < from)
        i++;
    *first = i;
    while (i + n < b->n && b->v[i + n].serial < to)
        n++;
    return n;
}
