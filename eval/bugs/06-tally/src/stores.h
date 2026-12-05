#ifndef TALLY_STORES_H
#define TALLY_STORES_H

#include <pthread.h>
#include <stdint.h>

#define MAX_STORES 1000   /* store numbers S001..S999 */

struct store {
	pthread_mutex_t lock;
	unsigned number;
	/* everything below is protected by lock */
	uint64_t count;        /* all transactions */
	uint64_t sales;
	uint64_t refunds;
	uint64_t voids;
	int64_t gross;         /* euro cents */
	int64_t refunded;
	int64_t net;
	int64_t largest_sale;
};

struct store_table {
	pthread_mutex_t lock;  /* protects slots[] and n */
	struct store *slots[MAX_STORES];
	unsigned n;
};

void stores_init(struct store_table *t);
void stores_free(struct store_table *t);

/* Returns the store with the given number, creating it on first use. */
struct store *stores_get(struct store_table *t, unsigned number);

/* Fills out[] with the stores in ascending order; returns how many. */
unsigned stores_list(struct store_table *t, struct store **out, unsigned cap);

/* These take s->lock themselves. */
void store_add_sale(struct store *s, int64_t cents);
void store_add_void(struct store *s);

/*
 * Adds a refund to the store's totals.  Callers hold the lock that
 * serialises refund processing (see returns.c).
 */
void store_apply_refund(struct store *s, int64_t cents);

#endif
