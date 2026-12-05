#include "entry.h"

#include <stdlib.h>
#include <string.h>

#include "util.h"

struct entry *entry_new(const char *key, size_t klen, uint32_t hash,
                        const char *val, size_t vlen)
{
    char *v = xmemdup(val, vlen);
    struct entry *e = xmalloc(sizeof *e + klen + 1);

    e->lru.prev = e->lru.next = NULL;
    e->chain = NULL;
    e->val = v;
    e->vlen = vlen;
    e->expires_at = 0;
    e->hits = 0;
    e->hash = hash;
    e->heap_idx = -1;
    e->klen = (uint32_t)klen;
    memcpy(e->key, key, klen);
    e->key[klen] = '\0';
    return e;
}

void entry_set_value(struct entry *e, const char *val, size_t vlen)
{
    char *v = xmemdup(val, vlen);
    free(e->val);
    e->val = v;
    e->vlen = vlen;
}

void entry_append(struct entry *e, const char *val, size_t vlen)
{
    e->val = xrealloc(e->val, e->vlen + vlen + 1);
    memcpy(e->val + e->vlen, val, vlen);
    e->vlen += vlen;
    e->val[e->vlen] = '\0';
}

void entry_free(struct entry *e)
{
    free(e->val);
    free(e);
}
