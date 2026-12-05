#ifndef KVSIM_ENTRY_H
#define KVSIM_ENTRY_H

#include <stddef.h>
#include <stdint.h>

#include "lru.h"

/* One cached key.  The key bytes are stored inline after the header; the
   value lives in its own buffer so APPEND can grow it in place. */
struct entry {
    struct lru_node lru;      /* must stay first: lru nodes map to entries */
    struct entry *chain;      /* next entry in the same hash bucket */
    char *val;
    size_t vlen;
    uint64_t expires_at;      /* 0 = no expiry */
    uint64_t hits;
    uint32_t hash;
    int32_t heap_idx;         /* position in the expiry heap, -1 if none */
    uint32_t klen;
    char key[];
};

#define ENTRY_OVERHEAD 48

static inline struct entry *entry_of(struct lru_node *n)
{
    return (struct entry *)n;
}

static inline size_t entry_size(const struct entry *e)
{
    return ENTRY_OVERHEAD + e->klen + e->vlen;
}

struct entry *entry_new(const char *key, size_t klen, uint32_t hash,
                        const char *val, size_t vlen);
void entry_set_value(struct entry *e, const char *val, size_t vlen);
void entry_append(struct entry *e, const char *val, size_t vlen);
void entry_free(struct entry *e);

#endif
