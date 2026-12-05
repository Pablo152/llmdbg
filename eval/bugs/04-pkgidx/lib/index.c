#include "manifest.h"

#include <stdlib.h>
#include <string.h>

static uint64_t hash_str(const char *s)
{
    uint64_t h = 1469598103934665603ull;
    while (*s) {
        h ^= (unsigned char)*s++;
        h *= 1099511628211ull;
    }
    return h;
}

void hindex_init(struct hindex *h, size_t cap)
{
    size_t n = 16;
    while (n < cap * 2)
        n <<= 1;
    h->slots = mf_alloc(n * sizeof *h->slots);
    h->cap = n;
    h->count = 0;
}

void hindex_free(struct hindex *h)
{
    free(h->slots);
    h->slots = NULL;
    h->cap = h->count = 0;
}

static void grow(struct hindex *h)
{
    struct hindex bigger;

    bigger.cap = h->cap * 2;
    bigger.count = 0;
    bigger.slots = mf_alloc(bigger.cap * sizeof *bigger.slots);
    for (size_t i = 0; i < h->cap; i++)
        if (h->slots[i].key)
            hindex_put(&bigger, h->slots[i].key, h->slots[i].pkg);
    free(h->slots);
    *h = bigger;
}

struct package *hindex_get(const struct hindex *h, const char *key)
{
    size_t mask = h->cap - 1, i = (size_t)hash_str(key) & mask;

    while (h->slots[i].key) {
        if (strcmp(h->slots[i].key, key) == 0)
            return h->slots[i].pkg;
        i = (i + 1) & mask;
    }
    return NULL;
}

/* Inserts key -> p unless key is already present.  Returns the package
   already registered under key, or NULL if p was inserted.  Keys are
   borrowed from the packages and must outlive the index. */
struct package *hindex_put(struct hindex *h, const char *key, struct package *p)
{
    size_t mask, i;

    if ((h->count + 1) * 4 > h->cap * 3)
        grow(h);
    mask = h->cap - 1;
    i = (size_t)hash_str(key) & mask;
    while (h->slots[i].key) {
        if (strcmp(h->slots[i].key, key) == 0)
            return h->slots[i].pkg;
        i = (i + 1) & mask;
    }
    h->slots[i].key = key;
    h->slots[i].pkg = p;
    h->count++;
    return NULL;
}

/* Rebuilds the capability and file indexes after all sections have been
   applied.  The name index is maintained while loading. */
void manifest_build_indexes(struct manifest *m)
{
    hindex_free(&m->by_provide);
    hindex_free(&m->by_file);
    hindex_init(&m->by_provide, m->npkgs * 2);
    hindex_init(&m->by_file, m->npkgs * 4);
    m->file_conflicts = 0;

    for (size_t i = 0; i < m->npkgs; i++) {
        struct package *p = m->pkgs[i];

        hindex_put(&m->by_provide, p->name, p);
        for (size_t j = 0; j < p->provides.n; j++)
            hindex_put(&m->by_provide, p->provides.v[j], p);
        for (size_t j = 0; j < p->files.n; j++) {
            struct package *owner = hindex_put(&m->by_file, p->files.v[j], p);
            if (owner && owner != p)
                m->file_conflicts++;
        }
    }
}

struct package *manifest_find(const struct manifest *m, const char *name)
{
    return hindex_get(&m->by_name, name);
}

struct package *manifest_provider(const struct manifest *m, const char *cap)
{
    return hindex_get(&m->by_provide, cap);
}

struct package *manifest_file_owner(const struct manifest *m, const char *path)
{
    return hindex_get(&m->by_file, path);
}
