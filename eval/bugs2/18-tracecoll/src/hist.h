/* hist.h - log-linear histogram of non-negative 32-bit values
 *
 * Values below HIST_SUB have a bucket each; above that every power of two
 * is split into HIST_SUB equal buckets, so a bucket is at most 1/8 of its
 * lower bound wide (three significant bits).
 */
#ifndef HIST_H
#define HIST_H

#include <stdint.h>

#define HIST_SUB_BITS	3u
#define HIST_SUB	(1u << HIST_SUB_BITS)
#define HIST_BUCKETS	(HIST_SUB + (32u - HIST_SUB_BITS) * HIST_SUB)

struct hist {
	uint64_t total;
	uint64_t negative;	/* values below zero, counted separately */
	uint32_t count[HIST_BUCKETS];
};

void hist_init(struct hist *h);
void hist_add(struct hist *h, int32_t v);
void hist_merge(struct hist *dst, const struct hist *src);

unsigned hist_bucket(uint32_t v);
uint32_t hist_bucket_low(unsigned b);
uint32_t hist_bucket_high(unsigned b);

/* Upper bound of the bucket holding the value of the given rank
 * (per mille, 1..1000); -1 if the histogram is empty. */
int64_t hist_quantile(const struct hist *h, unsigned per_mille);

#endif
