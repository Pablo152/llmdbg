/* bell.c - wake-up for a consumer that sleeps while all its inputs are empty
 *
 * The consumer announces that it is about to sleep (sleeping = 1) and then
 * checks its inputs once more; a producer publishes and then checks
 * sleeping.  Both pairs are sequentially consistent, so at least one side
 * sees the other's store: either the consumer finds the new data, or the
 * producer finds the consumer asleep and signals it under the mutex.
 */
#include "bell.h"

#include "util.h"

void bell_init(struct bell *b)
{
	atomic_init(&b->sleeping, 0);
	atomic_init(&b->rings, 0);
	if (pthread_mutex_init(&b->lock, NULL) != 0 ||
	    pthread_cond_init(&b->cond, NULL) != 0)
		die("bell: cannot initialise mutex or condition variable");
}

void bell_destroy(struct bell *b)
{
	pthread_cond_destroy(&b->cond);
	pthread_mutex_destroy(&b->lock);
}

void bell_ring(struct bell *b)
{
	if (atomic_load(&b->sleeping) == 0)
		return;
	pthread_mutex_lock(&b->lock);
	pthread_cond_signal(&b->cond);
	pthread_mutex_unlock(&b->lock);
	atomic_fetch_add_explicit(&b->rings, 1, memory_order_relaxed);
}

void bell_wait(struct bell *b, int (*ready)(void *), void *arg)
{
	pthread_mutex_lock(&b->lock);
	atomic_store(&b->sleeping, 1);
	while (!ready(arg))
		pthread_cond_wait(&b->cond, &b->lock);
	atomic_store(&b->sleeping, 0);
	pthread_mutex_unlock(&b->lock);
}
