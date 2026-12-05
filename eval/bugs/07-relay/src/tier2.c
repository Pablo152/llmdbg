#include "tier2.h"
#include "clock.h"

#include <pthread.h>
#include <stdlib.h>
#include <string.h>

struct obj {
	char *key;
	unsigned char *data;
	size_t len;
	struct obj *next;
};

#define T2_BUCKETS 4096

struct tier2 {
	pthread_mutex_t lock;
	int64_t write_us;
	int64_t read_us;
	uint64_t objects;
	struct obj *buckets[T2_BUCKETS];
};

static unsigned bucket(const char *s)
{
	unsigned h = 5381;
	while (*s)
		h = h * 33 + (unsigned char)*s++;
	return h % T2_BUCKETS;
}

struct tier2 *tier2_new(int64_t write_us, int64_t read_us)
{
	struct tier2 *t = calloc(1, sizeof *t);
	if (!t)
		return NULL;
	t->write_us = write_us;
	t->read_us = read_us;
	pthread_mutex_init(&t->lock, NULL);
	return t;
}

void tier2_free(struct tier2 *t)
{
	if (!t)
		return;
	for (unsigned i = 0; i < T2_BUCKETS; i++) {
		struct obj *o = t->buckets[i];
		while (o) {
			struct obj *next = o->next;
			free(o->key);
			free(o->data);
			free(o);
			o = next;
		}
	}
	pthread_mutex_destroy(&t->lock);
	free(t);
}

void tier2_put(struct tier2 *t, const char *key, const void *data, size_t len)
{
	unsigned char *copy = malloc(len ? len : 1);
	if (!copy)
		return;
	memcpy(copy, data, len);

	/* the write itself */
	sleep_us(t->write_us);

	unsigned b = bucket(key);
	pthread_mutex_lock(&t->lock);
	struct obj *o;
	for (o = t->buckets[b]; o; o = o->next)
		if (strcmp(o->key, key) == 0)
			break;
	if (o) {
		free(o->data);
	} else {
		o = calloc(1, sizeof *o);
		if (!o || !(o->key = strdup(key))) {
			pthread_mutex_unlock(&t->lock);
			free(o);
			free(copy);
			return;
		}
		o->next = t->buckets[b];
		t->buckets[b] = o;
		t->objects++;
	}
	o->data = copy;
	o->len = len;
	pthread_mutex_unlock(&t->lock);
}

int tier2_get(struct tier2 *t, const char *key, void *buf, size_t cap,
	      size_t *len)
{
	unsigned b = bucket(key);
	int found = 0;

	pthread_mutex_lock(&t->lock);
	for (struct obj *o = t->buckets[b]; o; o = o->next) {
		if (strcmp(o->key, key) == 0) {
			memcpy(buf, o->data, o->len < cap ? o->len : cap);
			*len = o->len;
			found = 1;
			break;
		}
	}
	pthread_mutex_unlock(&t->lock);
	if (found)
		sleep_us(t->read_us);
	return found;
}

uint64_t tier2_objects(struct tier2 *t)
{
	pthread_mutex_lock(&t->lock);
	uint64_t n = t->objects;
	pthread_mutex_unlock(&t->lock);
	return n;
}
