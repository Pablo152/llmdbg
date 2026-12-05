#ifndef KVSIM_CACHE_H
#define KVSIM_CACHE_H

#include <stddef.h>
#include <stdint.h>

#include "expiry.h"
#include "lru.h"
#include "table.h"

struct entry;

struct cache_stats {
    uint64_t sets;
    uint64_t gets;
    uint64_t hits;
    uint64_t misses;
    uint64_t deletes;
    uint64_t evicted;      /* removed to stay under max_bytes */
    uint64_t expired;      /* removed because their deadline passed */
};

struct cache {
    struct table table;
    struct lru_list lru;
    struct expiry exp;
    uint64_t now;          /* simulated clock, seconds */
    size_t bytes;
    size_t max_bytes;
    struct cache_stats stats;
};

enum { CACHE_OK = 0, CACHE_MISSING = -1, CACHE_NOT_INT = -2 };

void cache_init(struct cache *c, size_t max_bytes);
void cache_destroy(struct cache *c);

void cache_set(struct cache *c, const char *key, const char *val, size_t vlen,
               uint64_t ttl);
const struct entry *cache_get(struct cache *c, const char *key);
int cache_del(struct cache *c, const char *key);
int cache_expire(struct cache *c, const char *key, uint64_t ttl);
int cache_persist(struct cache *c, const char *key);
int64_t cache_ttl(struct cache *c, const char *key);
int cache_incr(struct cache *c, const char *key, int64_t by, int64_t *out);
int cache_append(struct cache *c, const char *key, const char *val,
                 size_t vlen, size_t *newlen);
size_t cache_tick(struct cache *c, uint64_t seconds);
size_t cache_keys(struct cache *c, const char *prefix, struct entry **out,
                  size_t max);
int cache_check(const struct cache *c);

#endif
