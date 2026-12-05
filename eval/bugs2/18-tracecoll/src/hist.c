/* hist.c - log-linear histogram of non-negative 32-bit values */
#include "hist.h"

#include <string.h>

#include "util.h"

void hist_init(struct hist *h)
{
	memset(h, 0, sizeof(*h));
}

unsigned hist_bucket(uint32_t v)
{
	unsigned e, sub;

	if (v < HIST_SUB)
		return v;
	e = msb32(v);
	sub = (v >> (e - HIST_SUB_BITS)) & (HIST_SUB - 1);
	return HIST_SUB + (e - HIST_SUB_BITS) * HIST_SUB + sub;
}

uint32_t hist_bucket_low(unsigned b)
{
	unsigned e, sub;

	if (b < HIST_SUB)
		return b;
	e = (b - HIST_SUB) / HIST_SUB + HIST_SUB_BITS;
	sub = (b - HIST_SUB) % HIST_SUB;
	return (uint32_t)(HIST_SUB + sub) << (e - HIST_SUB_BITS);
}

uint32_t hist_bucket_high(unsigned b)
{
	unsigned e;

	if (b < HIST_SUB)
		return b;
	e = (b - HIST_SUB) / HIST_SUB + HIST_SUB_BITS;
	return hist_bucket_low(b) + ((uint32_t)1 << (e - HIST_SUB_BITS)) - 1;
}

void hist_add(struct hist *h, int32_t v)
{
	h->total++;
	if (v < 0) {
		h->negative++;
		return;
	}
	h->count[hist_bucket((uint32_t)v)]++;
}

void hist_merge(struct hist *dst, const struct hist *src)
{
	unsigned b;

	dst->total += src->total;
	dst->negative += src->negative;
	for (b = 0; b < HIST_BUCKETS; b++)
		dst->count[b] += src->count[b];
}

int64_t hist_quantile(const struct hist *h, unsigned per_mille)
{
	uint64_t rank, seen;
	unsigned b;

	if (h->total == 0)
		return -1;
	if (per_mille == 0)
		per_mille = 1;
	if (per_mille > 1000)
		per_mille = 1000;
	/* Smallest rank r with r / total >= per_mille / 1000. */
	rank = (h->total * per_mille + 999) / 1000;
	if (rank == 0)
		rank = 1;
	seen = h->negative;
	if (seen >= rank)
		return -1;
	for (b = 0; b < HIST_BUCKETS; b++) {
		seen += h->count[b];
		if (seen >= rank)
			return hist_bucket_high(b);
	}
	return hist_bucket_high(HIST_BUCKETS - 1);
}
