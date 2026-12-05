/* alias.h - Walker's alias method for weighted choice (Vose's construction) */
#ifndef ALIAS_H
#define ALIAS_H

#include <stdint.h>

#include "rng.h"

struct alias {
	unsigned n;
	uint32_t total;		/* sum of the weights */
	uint32_t *cut;		/* keep column i when a draw below total is < cut[i] */
	uint16_t *other;	/* otherwise take other[i] */
};

/* Weights must be positive and sum to less than 2^31. */
void alias_build(struct alias *a, const uint32_t *weight, unsigned n);
unsigned alias_pick(const struct alias *a, struct rng *r);
void alias_free(struct alias *a);

#endif
