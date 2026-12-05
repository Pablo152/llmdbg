/* rng.h - PCG32 random number generator (O'Neill, pcg-random.org) */
#ifndef RNG_H
#define RNG_H

#include <stdint.h>

struct rng {
	uint64_t state;
	uint64_t inc;
};

void rng_seed(struct rng *r, uint64_t seed, uint64_t stream);
uint32_t rng_next(struct rng *r);
uint64_t rng_next64(struct rng *r);

/* Uniform in [0, bound); bound must not be 0. */
uint32_t rng_below(struct rng *r, uint32_t bound);

/* Uniform in [lo, hi]. */
int32_t rng_range(struct rng *r, int32_t lo, int32_t hi);

/* 1 with probability per_mille / 1000. */
int rng_chance(struct rng *r, unsigned per_mille);

/* Roughly geometric with the given mean (>= 1), capped at 8 * mean. */
uint32_t rng_geom(struct rng *r, uint32_t mean);

#endif
