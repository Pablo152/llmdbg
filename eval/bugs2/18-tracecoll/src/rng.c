/* rng.c - PCG32 random number generator */
#include "rng.h"

#define PCG_MULT 6364136223846793005ULL

void rng_seed(struct rng *r, uint64_t seed, uint64_t stream)
{
	r->state = 0;
	r->inc = (stream << 1) | 1u;
	rng_next(r);
	r->state += seed;
	rng_next(r);
}

uint32_t rng_next(struct rng *r)
{
	uint64_t old = r->state;
	uint32_t xorshifted, rot;

	r->state = old * PCG_MULT + r->inc;
	xorshifted = (uint32_t)(((old >> 18) ^ old) >> 27);
	rot = (uint32_t)(old >> 59);
	return (xorshifted >> rot) | (xorshifted << ((-rot) & 31));
}

uint64_t rng_next64(struct rng *r)
{
	uint64_t hi = rng_next(r);

	return (hi << 32) | rng_next(r);
}

uint32_t rng_below(struct rng *r, uint32_t bound)
{
	uint32_t threshold = -bound % bound;

	for (;;) {
		uint32_t v = rng_next(r);

		if (v >= threshold)
			return v % bound;
	}
}

int32_t rng_range(struct rng *r, int32_t lo, int32_t hi)
{
	uint32_t span;

	if (hi <= lo)
		return lo;
	span = (uint32_t)((int64_t)hi - lo) + 1u;
	if (span == 0)
		return (int32_t)rng_next(r);
	return (int32_t)((int64_t)lo + rng_below(r, span));
}

int rng_chance(struct rng *r, unsigned per_mille)
{
	return rng_below(r, 1000) < per_mille;
}

uint32_t rng_geom(struct rng *r, uint32_t mean)
{
	uint32_t n = 1;
	uint32_t cap;

	if (mean <= 1)
		return 1;
	cap = mean * 8;
	/* Each further step continues with probability (mean - 1) / mean. */
	while (n < cap && rng_below(r, mean) != 0)
		n++;
	return n;
}
