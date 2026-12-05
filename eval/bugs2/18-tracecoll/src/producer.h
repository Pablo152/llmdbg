/* producer.h - one trace source: generator, slot table, encoder and ring */
#ifndef PRODUCER_H
#define PRODUCER_H

#include <pthread.h>
#include <stdint.h>

#include "arena.h"
#include "catalog.h"
#include "dict.h"
#include "frame.h"
#include "gen.h"
#include "ring.h"
#include "slots.h"

/* What the source itself says it sent on one channel; the self-check
 * compares these with what the collector received. */
struct chan_totals {
	uint64_t events;
	int64_t sum;
	uint64_t payload_bytes;
	uint64_t payload_crc;	/* sum of the CRC-32C of each payload */
};

struct source {
	unsigned id;
	char name[FRAME_NAME_MAX];
	const struct profile *prof;
	uint64_t seed;
	uint32_t nevents;

	struct arena arena;		/* the memory below comes from here */
	struct ring ring;
	struct dict *dict;
	struct frame_writer fw;
	struct chan_totals *tot;	/* per channel */
	struct gen gen;
	struct slot_cache slots;

	uint64_t binds;
	uint64_t payload_bytes;
	pthread_t thread;
};

void source_init(struct source *s, unsigned id, const char *name,
		 const struct profile *p, uint64_t seed, uint32_t nevents,
		 size_t ring_size, struct bell *bell);
void source_free(struct source *s);

/* Payload coding used for a channel's payload model. */
unsigned source_coding(const struct chan_def *d);

/* Thread body; arg is the struct source. */
void *producer_main(void *arg);

#endif
