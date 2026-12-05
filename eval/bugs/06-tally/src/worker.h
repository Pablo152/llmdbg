#ifndef TALLY_WORKER_H
#define TALLY_WORKER_H

#include <pthread.h>
#include <stdint.h>

#include "fx.h"
#include "queue.h"
#include "returns.h"
#include "stores.h"

struct worker {
	pthread_t thread;
	unsigned id;
	struct queue *q;
	struct store_table *stores;
	struct returns *returns;
	const struct fx *fx;
	pthread_barrier_t *start;

	/* private to the worker until it has been joined */
	uint64_t batches;
	uint64_t lines;
	uint64_t malformed;
	uint64_t unknown_currency;
	uint64_t count;
	uint64_t sales;
	uint64_t refunds;
	uint64_t voids;
	int64_t net;
};

int worker_start(struct worker *w);
int worker_join(struct worker *w);

#endif
