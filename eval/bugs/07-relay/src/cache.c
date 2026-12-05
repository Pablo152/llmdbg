#include "cache.h"

#include <pthread.h>
#include <stdlib.h>
#include <string.h>

struct entry {
	char *key;
	unsigned char *data;
	size_t len;
	uint32_t hash;
	struct entry *hnext;          /* hash chain */
	struct entry *prev, *next;    /* LRU list, most recent first */
};

struct cache {
	pthread_mutex_t lock;
	size_t capacity;
	size_t count;
	size_t bytes;
	uint64_t evictions;
	struct entry **buckets;
	size_t nbuckets;
	struct entry *head, *tail;
	cache_evict_fn on_evict;
	void *evict_arg;
};

static uint32_t hash_key(const char *s)
{
	uint32_t h = 2166136261u;
	while (*s) {
		h ^= (unsigned char)*s++;
		h *= 16777619u;
	}
	return h;
}

struct cache *cache_new(size_t capacity, cache_evict_fn on_evict, void *arg)
{
	struct cache *c = calloc(1, sizeof *c);
	if (!c)
		return NULL;
	c->capacity = capacity ? capacity : 1;
	c->nbuckets = 1;
	while (c->nbuckets < c->capacity * 2)
		c->nbuckets <<= 1;
	c->buckets = calloc(c->nbuckets, sizeof *c->buckets);
	if (!c->buckets) {
		free(c);
		return NULL;
	}
	c->on_evict = on_evict;
	c->evict_arg = arg;
	pthread_mutex_init(&c->lock, NULL);
	return c;
}

static void free_entry(struct entry *e)
{
	free(e->key);
	free(e->data);
	free(e);
}

void cache_free(struct cache *c)
{
	if (!c)
		return;
	struct entry *e = c->head;
	while (e) {
		struct entry *next = e->next;
		free_entry(e);
		e = next;
	}
	free(c->buckets);
	pthread_mutex_destroy(&c->lock);
	free(c);
}

static struct entry *find(struct cache *c, const char *key, uint32_t h)
{
	for (struct entry *e = c->buckets[h & (c->nbuckets - 1)]; e; e = e->hnext)
		if (e->hash == h && strcmp(e->key, key) == 0)
			return e;
	return NULL;
}

static void lru_unlink(struct cache *c, struct entry *e)
{
	if (e->prev)
		e->prev->next = e->next;
	else
		c->head = e->next;
	if (e->next)
		e->next->prev = e->prev;
	else
		c->tail = e->prev;
	e->prev = e->next = NULL;
}

static void lru_push_front(struct cache *c, struct entry *e)
{
	e->prev = NULL;
	e->next = c->head;
	if (c->head)
		c->head->prev = e;
	c->head = e;
	if (!c->tail)
		c->tail = e;
}

static void hash_remove(struct cache *c, struct entry *e)
{
	struct entry **pp = &c->buckets[e->hash & (c->nbuckets - 1)];
	while (*pp && *pp != e)
		pp = &(*pp)->hnext;
	if (*pp)
		*pp = e->hnext;
}

int cache_get(struct cache *c, const char *key, void *buf, size_t cap,
	      size_t *len)
{
	uint32_t h = hash_key(key);
	int hit = 0;

	pthread_mutex_lock(&c->lock);
	struct entry *e = find(c, key, h);
	if (e) {
		lru_unlink(c, e);
		lru_push_front(c, e);
		memcpy(buf, e->data, e->len < cap ? e->len : cap);
		*len = e->len;
		hit = 1;
	}
	pthread_mutex_unlock(&c->lock);
	return hit;
}

static void evict_one(struct cache *c)
{
	struct entry *victim = c->tail;
	if (!victim)
		return;
	lru_unlink(c, victim);
	hash_remove(c, victim);
	c->count--;
	c->bytes -= victim->len;
	c->evictions++;
	if (c->on_evict)
		c->on_evict(c->evict_arg, victim->key, victim->data, victim->len);
	free_entry(victim);
}

void cache_put(struct cache *c, const char *key, const void *data, size_t len)
{
	uint32_t h = hash_key(key);
	struct entry *n = malloc(sizeof *n);
	char *k = strdup(key);
	unsigned char *d = malloc(len ? len : 1);
	if (!n || !k || !d) {
		free(n);
		free(k);
		free(d);
		return;
	}
	memcpy(d, data, len);
	n->key = k;
	n->data = d;
	n->len = len;
	n->hash = h;

	pthread_mutex_lock(&c->lock);
	struct entry *old = find(c, key, h);
	if (old) {
		/* another worker fetched the same object first; keep the newer copy */
		lru_unlink(c, old);
		hash_remove(c, old);
		c->count--;
		c->bytes -= old->len;
		free_entry(old);
	}
	while (c->count >= c->capacity)
		evict_one(c);
	size_t b = h & (c->nbuckets - 1);
	n->hnext = c->buckets[b];
	c->buckets[b] = n;
	lru_push_front(c, n);
	c->count++;
	c->bytes += len;
	pthread_mutex_unlock(&c->lock);
}

size_t cache_count(struct cache *c)
{
	pthread_mutex_lock(&c->lock);
	size_t n = c->count;
	pthread_mutex_unlock(&c->lock);
	return n;
}

size_t cache_bytes(struct cache *c)
{
	pthread_mutex_lock(&c->lock);
	size_t n = c->bytes;
	pthread_mutex_unlock(&c->lock);
	return n;
}

uint64_t cache_evictions(struct cache *c)
{
	pthread_mutex_lock(&c->lock);
	uint64_t n = c->evictions;
	pthread_mutex_unlock(&c->lock);
	return n;
}
