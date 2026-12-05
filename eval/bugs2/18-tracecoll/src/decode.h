/* decode.h - the collector's view of one source's frame stream */
#ifndef DECODE_H
#define DECODE_H

#include <stdint.h>

#include "agg.h"
#include "dict.h"
#include "frame.h"
#include "ring.h"
#include "slots.h"
#include "window.h"

#define DEC_UNBOUND	0xffffu
#define DEC_NO_SLOT	0xffu
#define DEC_TEXT_MAX	4096	/* decoded text payload */

struct source;

/* A blob being put together from its FRAG frames. */
struct reasm {
	int active;
	uint32_t seq;			/* of the EVENT it belongs to */
	struct agg_chan *agg;
	int32_t value;
	uint64_t t;
	uint32_t total;
	uint32_t have;
	unsigned char *buf;		/* BLOB_MAX bytes */
};

struct decoder {
	const struct source *src;
	unsigned nchan;
	struct agg_chan *agg;		/* per channel of the source */

	uint16_t slot_chan[SLOT_COUNT];	/* channel bound to each slot */
	unsigned last_slot;		/* slot of the previous event ... */
	struct agg_chan *last_agg;	/* ... and its channel */

	struct dict dict;		/* mirrors the source's */
	struct reasm blob;
	unsigned char text[DEC_TEXT_MAX];

	uint64_t clock;			/* simulated time of the last event */
	struct window win;		/* events per simulated second */
	uint32_t next_seq;
	uint64_t frames;
	uint64_t binds;
	uint64_t events;
	uint64_t blobs;
	uint64_t frags;
	uint64_t payload_bytes;
	uint64_t seq_gaps;
	uint32_t first_gap;		/* sequence number expected at the first gap */

	int hello_seen;
	int eos_seen;
	uint32_t eos_events;
	uint64_t eos_clock;
	uint64_t eos_blobs;
};

void decoder_init(struct decoder *d, const struct source *src);
void decoder_free(struct decoder *d);

/* Take one frame; returns 1 once the end-of-stream frame is in. */
int decoder_feed(struct decoder *d, const struct ring_rec *rec);

#endif
