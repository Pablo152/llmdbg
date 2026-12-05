#include "cache.h"

#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "entry.h"
#include "util.h"

enum evict_reason { EVICT_DELETE, EVICT_LRU, EVICT_EXPIRED };

void cache_init(struct cache *c, size_t max_bytes)
{
    table_init(&c->table, 64);
    lru_init(&c->lru);
    expiry_init(&c->exp);
    c->now = 0;
    c->bytes = 0;
    c->max_bytes = max_bytes;
    memset(&c->stats, 0, sizeof c->stats);
}

void cache_destroy(struct cache *c)
{
    struct lru_node *n;

    while ((n = lru_tail(&c->lru)) != NULL) {
        struct entry *e = entry_of(n);
        lru_unlink(&c->lru, n);
        entry_free(e);
    }
    table_destroy(&c->table);
    expiry_destroy(&c->exp);
}

static struct entry *lookup(struct cache *c, const char *key)
{
    size_t klen = strlen(key);
    return table_find(&c->table, key, klen, hash_bytes(key, klen));
}

/* Unlinks e from every index it is in and frees it.  Entries popped from
   the expiry heap arrive with heap_idx already cleared. */
static void evict(struct cache *c, struct entry *e, enum evict_reason why)
{
    lru_unlink(&c->lru, &e->lru);
    if (table_remove(&c->table, e) != 0)
        die("evict: '%s' missing from table", e->key);
    if (e->heap_idx >= 0)
        expiry_remove(&c->exp, e);
    c->bytes -= entry_size(e);
    switch (why) {
    case EVICT_DELETE:  c->stats.deletes++; break;
    case EVICT_LRU:     c->stats.evicted++; break;
    case EVICT_EXPIRED: c->stats.expired++; break;
    }
    entry_free(e);
}

static int is_expired(const struct cache *c, const struct entry *e)
{
    return e->expires_at != 0 && e->expires_at <= c->now;
}

/* Lookup that honours deadlines that passed between ticks. */
static struct entry *lookup_live(struct cache *c, const char *key)
{
    struct entry *e = lookup(c, key);

    if (e && is_expired(c, e)) {
        evict(c, e, EVICT_EXPIRED);
        return NULL;
    }
    return e;
}

static void enforce_limit(struct cache *c, const struct entry *keep)
{
    while (c->bytes > c->max_bytes) {
        struct lru_node *n = lru_tail(&c->lru);
        if (!n || entry_of(n) == keep)
            break;
        evict(c, entry_of(n), EVICT_LRU);
    }
}

/* e takes over old's place in the LRU list and the table. */
static void replace_entry(struct cache *c, struct entry *old, struct entry *e)
{
    lru_replace(&old->lru, &e->lru);
    lru_move_front(&c->lru, &e->lru);
    table_replace(&c->table, old, e);

    if (e->expires_at && old->heap_idx >= 0)
        expiry_retarget(&c->exp, old, e, e->expires_at);
    else if (e->expires_at)
        expiry_push(&c->exp, e, e->expires_at);

    e->hits = old->hits;
    c->bytes -= entry_size(old);
    entry_free(old);
}

void cache_set(struct cache *c, const char *key, const char *val, size_t vlen,
               uint64_t ttl)
{
    size_t klen = strlen(key);
    uint32_t h = hash_bytes(key, klen);
    struct entry *old = table_find(&c->table, key, klen, h);
    struct entry *e = entry_new(key, klen, h, val, vlen);

    if (ttl)
        e->expires_at = c->now + ttl;

    if (old) {
        replace_entry(c, old, e);
    } else {
        table_insert(&c->table, e);
        lru_push_front(&c->lru, &e->lru);
        if (e->expires_at)
            expiry_push(&c->exp, e, e->expires_at);
    }
    c->bytes += entry_size(e);
    c->stats.sets++;
    enforce_limit(c, e);
}

const struct entry *cache_get(struct cache *c, const char *key)
{
    struct entry *e = lookup_live(c, key);

    c->stats.gets++;
    if (!e) {
        c->stats.misses++;
        return NULL;
    }
    c->stats.hits++;
    e->hits++;
    lru_move_front(&c->lru, &e->lru);
    return e;
}

int cache_del(struct cache *c, const char *key)
{
    struct entry *e = lookup_live(c, key);

    if (!e)
        return CACHE_MISSING;
    evict(c, e, EVICT_DELETE);
    return CACHE_OK;
}

int cache_expire(struct cache *c, const char *key, uint64_t ttl)
{
    struct entry *e = lookup_live(c, key);

    if (!e)
        return CACHE_MISSING;
    if (ttl == 0) {
        evict(c, e, EVICT_EXPIRED);
        return CACHE_OK;
    }
    e->expires_at = c->now + ttl;
    if (e->heap_idx >= 0)
        expiry_update(&c->exp, e, e->expires_at);
    else
        expiry_push(&c->exp, e, e->expires_at);
    return CACHE_OK;
}

int cache_persist(struct cache *c, const char *key)
{
    struct entry *e = lookup_live(c, key);

    if (!e)
        return CACHE_MISSING;
    if (e->heap_idx >= 0)
        expiry_remove(&c->exp, e);
    e->expires_at = 0;
    return CACHE_OK;
}

/* Seconds left, -1 when the key has no deadline, -2 when it is missing. */
int64_t cache_ttl(struct cache *c, const char *key)
{
    struct entry *e = lookup_live(c, key);

    if (!e)
        return -2;
    if (!e->expires_at)
        return -1;
    return (int64_t)(e->expires_at - c->now);
}

int cache_incr(struct cache *c, const char *key, int64_t by, int64_t *out)
{
    struct entry *e = lookup_live(c, key);
    int64_t v = 0;
    char buf[32];
    int n;

    if (e && parse_i64(e->val, &v) != 0)
        return CACHE_NOT_INT;
    v += by;
    n = snprintf(buf, sizeof buf, "%" PRId64, v);
    if (e) {
        c->bytes -= entry_size(e);
        entry_set_value(e, buf, (size_t)n);
        c->bytes += entry_size(e);
        lru_move_front(&c->lru, &e->lru);
    } else {
        cache_set(c, key, buf, (size_t)n, 0);
    }
    *out = v;
    return CACHE_OK;
}

int cache_append(struct cache *c, const char *key, const char *val,
                 size_t vlen, size_t *newlen)
{
    struct entry *e = lookup_live(c, key);

    if (!e) {
        cache_set(c, key, val, vlen, 0);
        *newlen = vlen;
        return CACHE_OK;
    }
    c->bytes -= entry_size(e);
    entry_append(e, val, vlen);
    c->bytes += entry_size(e);
    lru_move_front(&c->lru, &e->lru);
    enforce_limit(c, e);
    *newlen = e->vlen;
    return CACHE_OK;
}

/* Advances the clock and drops every entry whose deadline has passed.
   Returns the number of entries removed. */
size_t cache_tick(struct cache *c, uint64_t seconds)
{
    size_t n = 0;

    c->now += seconds;
    while (expiry_due(&c->exp, c->now)) {
        struct entry *e = expiry_pop(&c->exp);
        evict(c, e, EVICT_EXPIRED);
        n++;
    }
    return n;
}

size_t cache_keys(struct cache *c, const char *prefix, struct entry **out,
                  size_t max)
{
    return table_collect(&c->table, prefix, out, max);
}

/* Cross-checks the three indexes.  Returns 0 when they agree. */
int cache_check(const struct cache *c)
{
    size_t bytes = 0, n = 0;
    const struct lru_node *p;

    if (lru_check(&c->lru) != 0)
        return -1;
    if (expiry_check(&c->exp) != 0)
        return -2;
    for (p = c->lru.head.next; p != &c->lru.head; p = p->next) {
        const struct entry *e = (const struct entry *)p;
        bytes += entry_size(e);
        n++;
    }
    if (n != c->table.count)
        return -3;
    if (bytes != c->bytes)
        return -4;
    return 0;
}
