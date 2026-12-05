#ifndef TALLY_QUEUE_H
#define TALLY_QUEUE_H

#include <pthread.h>
#include <stddef.h>

/* A batch of export lines: one buffer, lines separated by '\n'. */
struct batch {
	size_t seq;
	char *text;
	size_t len;
	unsigned lines;
};

/* Bounded multi-producer multi-consumer queue of batches. */
struct queue {
	pthread_mutex_t lock;
	pthread_cond_t not_empty;
	pthread_cond_t not_full;
	struct batch **items;
	size_t cap;
	size_t head;
	size_t count;
	int closed;
};

int queue_init(struct queue *q, size_t cap);
void queue_destroy(struct queue *q);

/* Blocks while full.  Returns -1 if the queue was closed. */
int queue_push(struct queue *q, struct batch *b);

/* Blocks while empty.  Returns NULL once closed and drained. */
struct batch *queue_pop(struct queue *q);

/* No more pushes; wakes all waiting consumers. */
void queue_close(struct queue *q);

void batch_free(struct batch *b);

#endif
