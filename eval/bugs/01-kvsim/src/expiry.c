#include "expiry.h"

#include <stdlib.h>

#include "entry.h"
#include "util.h"

void expiry_init(struct expiry *x)
{
    x->v = NULL;
    x->n = x->cap = 0;
}

void expiry_destroy(struct expiry *x)
{
    free(x->v);
    expiry_init(x);
}

static void place(struct expiry *x, size_t i, struct exp_node node)
{
    x->v[i] = node;
    node.e->heap_idx = (int32_t)i;
}

static void sift_up(struct expiry *x, size_t i)
{
    struct exp_node node = x->v[i];

    while (i > 0) {
        size_t parent = (i - 1) / 2;
        if (x->v[parent].when <= node.when)
            break;
        place(x, i, x->v[parent]);
        i = parent;
    }
    place(x, i, node);
}

static void sift_down(struct expiry *x, size_t i)
{
    struct exp_node node = x->v[i];

    for (;;) {
        size_t l = 2 * i + 1, r = l + 1, m = i;
        uint64_t best = node.when;

        if (l < x->n && x->v[l].when < best) {
            m = l;
            best = x->v[l].when;
        }
        if (r < x->n && x->v[r].when < best)
            m = r;
        if (m == i)
            break;
        place(x, i, x->v[m]);
        i = m;
    }
    place(x, i, node);
}

static void fix(struct expiry *x, size_t i)
{
    if (i > 0 && x->v[(i - 1) / 2].when > x->v[i].when)
        sift_up(x, i);
    else
        sift_down(x, i);
}

void expiry_push(struct expiry *x, struct entry *e, uint64_t when)
{
    if (x->n == x->cap) {
        x->cap = x->cap ? x->cap * 2 : 16;
        x->v = xrealloc(x->v, x->cap * sizeof *x->v);
    }
    x->v[x->n].when = when;
    x->v[x->n].e = e;
    e->heap_idx = (int32_t)x->n;
    x->n++;
    sift_up(x, x->n - 1);
}

void expiry_remove(struct expiry *x, struct entry *e)
{
    size_t i = (size_t)e->heap_idx;

    if (e->heap_idx < 0 || i >= x->n || x->v[i].e != e)
        die("expiry_remove: '%s' has no deadline", e->key);
    e->heap_idx = -1;
    x->n--;
    if (i == x->n)
        return;
    place(x, i, x->v[x->n]);
    fix(x, i);
}

void expiry_update(struct expiry *x, struct entry *e, uint64_t when)
{
    size_t i = (size_t)e->heap_idx;

    if (e->heap_idx < 0 || i >= x->n || x->v[i].e != e)
        die("expiry_update: '%s' has no deadline", e->key);
    x->v[i].when = when;
    fix(x, i);
}

/* Hands old's slot to e with a new deadline. */
void expiry_retarget(struct expiry *x, struct entry *old, struct entry *e,
                     uint64_t when)
{
    size_t i = (size_t)old->heap_idx;

    if (old->heap_idx < 0 || i >= x->n || x->v[i].e != old)
        die("expiry_retarget: '%s' has no deadline", old->key);
    old->heap_idx = -1;
    x->v[i].e = e;
    x->v[i].when = when;
    e->heap_idx = (int32_t)i;
    fix(x, i);
}

int expiry_due(const struct expiry *x, uint64_t now)
{
    return x->n > 0 && x->v[0].when <= now;
}

struct entry *expiry_pop(struct expiry *x)
{
    struct entry *e;

    if (x->n == 0)
        return NULL;
    e = x->v[0].e;
    e->heap_idx = -1;
    x->n--;
    if (x->n > 0) {
        place(x, 0, x->v[x->n]);
        sift_down(x, 0);
    }
    return e;
}

/* Verifies the heap property; returns the index of the first bad node + 1,
   or 0 when the heap is consistent. */
int expiry_check(const struct expiry *x)
{
    for (size_t i = 1; i < x->n; i++)
        if (x->v[(i - 1) / 2].when > x->v[i].when)
            return (int)i + 1;
    return 0;
}
