#include "table.h"

#include <stdlib.h>
#include <string.h>

#include "entry.h"
#include "util.h"

void table_init(struct table *t, size_t nbuckets)
{
    size_t n = 8;
    while (n < nbuckets)
        n <<= 1;
    t->buckets = xcalloc(n, sizeof *t->buckets);
    t->nbuckets = n;
    t->count = 0;
}

void table_destroy(struct table *t)
{
    free(t->buckets);
    t->buckets = NULL;
    t->nbuckets = t->count = 0;
}

static size_t slot(const struct table *t, uint32_t hash)
{
    return hash & (t->nbuckets - 1);
}

static void grow(struct table *t)
{
    size_t n = t->nbuckets * 2;
    struct entry **nb = xcalloc(n, sizeof *nb);

    for (size_t i = 0; i < t->nbuckets; i++) {
        struct entry *e = t->buckets[i];
        while (e) {
            struct entry *next = e->chain;
            size_t s = e->hash & (n - 1);
            e->chain = nb[s];
            nb[s] = e;
            e = next;
        }
    }
    free(t->buckets);
    t->buckets = nb;
    t->nbuckets = n;
}

struct entry *table_find(const struct table *t, const char *key, size_t klen,
                         uint32_t hash)
{
    struct entry *e;

    for (e = t->buckets[slot(t, hash)]; e; e = e->chain)
        if (e->hash == hash && e->klen == klen && memcmp(e->key, key, klen) == 0)
            return e;
    return NULL;
}

void table_insert(struct table *t, struct entry *e)
{
    size_t s;

    if (t->count + 1 > t->nbuckets - t->nbuckets / 4)
        grow(t);
    s = slot(t, e->hash);
    e->chain = t->buckets[s];
    t->buckets[s] = e;
    t->count++;
}

int table_remove(struct table *t, struct entry *e)
{
    struct entry **pp;

    for (pp = &t->buckets[slot(t, e->hash)]; *pp; pp = &(*pp)->chain) {
        if (*pp == e) {
            *pp = e->chain;
            e->chain = NULL;
            t->count--;
            return 0;
        }
    }
    return -1;
}

/* e takes old's place in its bucket; both must have the same key. */
void table_replace(struct table *t, struct entry *old, struct entry *e)
{
    struct entry **pp;

    for (pp = &t->buckets[slot(t, old->hash)]; *pp; pp = &(*pp)->chain) {
        if (*pp == old) {
            e->chain = old->chain;
            *pp = e;
            old->chain = NULL;
            return;
        }
    }
    die("table_replace: entry '%s' is not in the table", old->key);
}

static int cmp_key(const void *a, const void *b)
{
    const struct entry *x = *(const struct entry *const *)a;
    const struct entry *y = *(const struct entry *const *)b;
    return strcmp(x->key, y->key);
}

size_t table_collect(const struct table *t, const char *prefix,
                     struct entry **out, size_t max)
{
    size_t n = 0, plen = strlen(prefix);

    for (size_t i = 0; i < t->nbuckets; i++) {
        for (struct entry *e = t->buckets[i]; e; e = e->chain) {
            if (e->klen < plen || memcmp(e->key, prefix, plen) != 0)
                continue;
            if (n < max)
                out[n++] = e;
        }
    }
    qsort(out, n, sizeof *out, cmp_key);
    return n;
}
