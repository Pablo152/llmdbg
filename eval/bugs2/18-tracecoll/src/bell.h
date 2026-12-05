/* bell.h - wake-up for a consumer that sleeps while all its inputs are empty */
#ifndef BELL_H
#define BELL_H

#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>

struct bell {
	_Atomic int sleeping;
	pthread_mutex_t lock;
	pthread_cond_t cond;
	_Atomic uint64_t rings;		/* wake-ups delivered */
};

void bell_init(struct bell *b);
void bell_destroy(struct bell *b);

/*
 * Producer side, after publishing new data.  The data must have been
 * published with a sequentially consistent store before this is called.
 */
void bell_ring(struct bell *b);

/*
 * Consumer side: sleep until ready(arg) returns non-zero.  ready() must read
 * the producers' published positions with sequentially consistent loads.
 */
void bell_wait(struct bell *b, int (*ready)(void *), void *arg);

#endif
