#ifndef RELAY_CACHE_H
#define RELAY_CACHE_H

#include <stddef.h>
#include <stdint.h>

/*
 * The relay's first-tier cache: an LRU map from object path to object
 * bytes, bounded by entry count.  All functions are thread-safe.
 */
struct cache;

/*
 * Called for every entry pushed out of the cache so that the owner can
 * demote it to the next tier.  The cache keeps the entry's key and data
 * alive for the duration of the call.
 */
typedef void (*cache_evict_fn)(void *arg, const char *key, const void *data,
			       size_t len);

struct cache *cache_new(size_t capacity, cache_evict_fn on_evict, void *arg);
void cache_free(struct cache *c);

/*
 * Copies the object into buf (up to cap bytes) and returns 1 on a hit,
 * 0 on a miss.  *len receives the full object length on a hit.
 */
int cache_get(struct cache *c, const char *key, void *buf, size_t cap,
	      size_t *len);

/* Inserts or replaces an object, evicting the least recently used. */
void cache_put(struct cache *c, const char *key, const void *data, size_t len);

size_t cache_count(struct cache *c);
size_t cache_bytes(struct cache *c);
uint64_t cache_evictions(struct cache *c);

#endif
