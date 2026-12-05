#ifndef KVSIM_TABLE_H
#define KVSIM_TABLE_H

#include <stddef.h>
#include <stdint.h>

struct entry;

/* Chained hash table of entries.  The table does not own the entries. */
struct table {
    struct entry **buckets;
    size_t nbuckets;          /* power of two */
    size_t count;
};

void table_init(struct table *t, size_t nbuckets);
void table_destroy(struct table *t);
struct entry *table_find(const struct table *t, const char *key, size_t klen,
                         uint32_t hash);
void table_insert(struct table *t, struct entry *e);
int table_remove(struct table *t, struct entry *e);
void table_replace(struct table *t, struct entry *old, struct entry *e);

/* Collects up to max entries whose key starts with prefix, sorted by key.
   Returns the number collected. */
size_t table_collect(const struct table *t, const char *prefix,
                     struct entry **out, size_t max);

#endif
