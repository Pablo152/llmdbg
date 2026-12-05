/* gen.h - deterministic event generator for one source */
#ifndef GEN_H
#define GEN_H

#include <stdint.h>

#include "alias.h"
#include "catalog.h"
#include "rng.h"

#define GEN_MAX_PAYLOAD	8192
#define GEN_MAX_TEXT	192	/* text and tag payloads */

_Static_assert(GEN_MAX_PAYLOAD >= 2 * CATALOG_MAX_SAMPLES &&
	       GEN_MAX_PAYLOAD >= CATALOG_MAX_BLOB_KIB * 1024,
	       "room for the largest payload");

struct gen_chan {
	const struct chan_def *def;
	int32_t gauge;		/* VM_GAUGE: current level */
	uint32_t phase;		/* PM_SAMPLES: position in the wave */
	struct alias codes;	/* VM_CODE: choice of code */
};

struct event {
	unsigned chan;
	uint32_t tdelta;
	int32_t value;
	uint16_t plen;
	unsigned char payload[GEN_MAX_PAYLOAD];
};

struct gen {
	struct rng rng;
	const struct profile *prof;
	struct gen_chan *ch;
	struct alias pick;	/* channel of the next burst, by weight */
	unsigned dump_group;	/* template group of blob lines */
	unsigned cur;		/* channel of the current burst */
	unsigned left;		/* events left in the current burst */
	uint64_t clock;		/* simulated microseconds */
	uint64_t events;
	uint64_t bursts;
};

void gen_init(struct gen *g, const struct profile *p, uint64_t seed, unsigned stream);
void gen_next(struct gen *g, struct event *ev);
void gen_free(struct gen *g);

#endif
