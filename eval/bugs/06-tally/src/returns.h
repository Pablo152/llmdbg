#ifndef TALLY_RETURNS_H
#define TALLY_RETURNS_H

#include <pthread.h>
#include <stdint.h>

#include "stores.h"
#include "txn.h"

/*
 * Refund bookkeeping: totals by reason, and the large-refund list that
 * goes to the loss-prevention team.
 */
struct returns {
	pthread_mutex_t lock;
	uint64_t count[RR_COUNT];
	int64_t cents[RR_COUNT];
	int64_t review_threshold;  /* refunds at or above this are flagged */
	uint64_t flagged;
	int64_t flagged_cents;
};

void returns_init(struct returns *r, int64_t review_threshold);
void returns_destroy(struct returns *r);

/* Records a refund of `cents` against store s. */
void returns_apply(struct returns *r, struct store *s, const struct txn *t,
		   int64_t cents);

#endif
