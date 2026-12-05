#include "stores.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void stores_init(struct store_table *t)
{
	memset(t, 0, sizeof *t);
	pthread_mutex_init(&t->lock, NULL);
}

void stores_free(struct store_table *t)
{
	for (unsigned i = 0; i < MAX_STORES; i++) {
		if (t->slots[i]) {
			pthread_mutex_destroy(&t->slots[i]->lock);
			free(t->slots[i]);
		}
	}
	pthread_mutex_destroy(&t->lock);
}

struct store *stores_get(struct store_table *t, unsigned number)
{
	if (number >= MAX_STORES)
		return NULL;

	pthread_mutex_lock(&t->lock);
	struct store *s = t->slots[number];
	if (!s) {
		s = calloc(1, sizeof *s);
		if (!s) {
			pthread_mutex_unlock(&t->lock);
			fprintf(stderr, "tally: out of memory\n");
			exit(2);
		}
		pthread_mutex_init(&s->lock, NULL);
		s->number = number;
		t->slots[number] = s;
		t->n++;
	}
	pthread_mutex_unlock(&t->lock);
	return s;
}

unsigned stores_list(struct store_table *t, struct store **out, unsigned cap)
{
	unsigned n = 0;
	pthread_mutex_lock(&t->lock);
	for (unsigned i = 0; i < MAX_STORES && n < cap; i++)
		if (t->slots[i])
			out[n++] = t->slots[i];
	pthread_mutex_unlock(&t->lock);
	return n;
}

void store_add_sale(struct store *s, int64_t cents)
{
	pthread_mutex_lock(&s->lock);
	s->count++;
	s->sales++;
	s->gross += cents;
	s->net += cents;
	if (cents > s->largest_sale)
		s->largest_sale = cents;
	pthread_mutex_unlock(&s->lock);
}

void store_add_void(struct store *s)
{
	pthread_mutex_lock(&s->lock);
	s->count++;
	s->voids++;
	pthread_mutex_unlock(&s->lock);
}

void store_apply_refund(struct store *s, int64_t cents)
{
	s->count++;
	s->refunds++;
	s->refunded += cents;
	s->net -= cents;
}
