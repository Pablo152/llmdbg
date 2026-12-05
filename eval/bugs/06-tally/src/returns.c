#include "returns.h"

#include <string.h>

void returns_init(struct returns *r, int64_t review_threshold)
{
	memset(r, 0, sizeof *r);
	pthread_mutex_init(&r->lock, NULL);
	r->review_threshold = review_threshold;
}

void returns_destroy(struct returns *r)
{
	pthread_mutex_destroy(&r->lock);
}

void returns_apply(struct returns *r, struct store *s, const struct txn *t,
		   int64_t cents)
{
	enum refund_reason why = t->reason < RR_COUNT ? t->reason : RR_OTHER;

	pthread_mutex_lock(&r->lock);
	r->count[why]++;
	r->cents[why] += cents;
	if (cents >= r->review_threshold) {
		r->flagged++;
		r->flagged_cents += cents;
	}
	/* keep the reason totals and the store's refund totals in step */
	store_apply_refund(s, cents);
	pthread_mutex_unlock(&r->lock);
}
