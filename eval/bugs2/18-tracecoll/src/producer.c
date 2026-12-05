/* producer.c - one trace source: generate events and write them as frames */
#include "producer.h"

#include <limits.h>
#include <stdlib.h>
#include <string.h>

#include "crc32c.h"
#include "plan.h"
#include "util.h"

#define PUBLISH_BATCH	32

void source_init(struct source *s, unsigned id, const char *name,
		 const struct profile *p, uint64_t seed, uint32_t nevents,
		 size_t ring_size, struct bell *bell)
{
	struct plan_cfg cfg = {
		.ring_size = ring_size,
		.max_rec = FRAME_MAX_REC,
		.inline_max = FRAME_INLINE_MAX,
		.nchan = p->nchan,
	};
	void *part[PART_COUNT];
	struct plan pl;
	unsigned i;

	memset(s, 0, sizeof(*s));
	s->id = id;
	strlcpy_(s->name, name, sizeof(s->name));
	s->prof = p;
	s->seed = seed;
	s->nevents = nevents;

	/* All long-lived memory of the source, in one arena. */
	plan_init(&pl, &cfg, ARENA_ALIGN);
	arena_init(&s->arena, s->name, pl.total);
	for (i = 0; i < PART_COUNT; i++)
		part[i] = arena_alloc(&s->arena, pl.size[i]);

	ring_init(&s->ring, part[PART_RING], ring_size, FRAME_MAX_REC,
		  PUBLISH_BATCH, bell);
	s->dict = part[PART_DICT];
	dict_init(s->dict);
	frame_writer_init(&s->fw, &s->ring, s->dict, part[PART_SCRATCH]);
	s->tot = part[PART_TOTALS];

	/* Each source draws from its own PCG stream as well as its own seed. */
	gen_init(&s->gen, p, seed, id + 1);
	slots_init(&s->slots, p->nchan);
}

void source_free(struct source *s)
{
	slots_free(&s->slots);
	gen_free(&s->gen);
	ring_destroy(&s->ring);
	arena_free(&s->arena);
	s->dict = NULL;
	s->tot = NULL;
}

unsigned source_coding(const struct chan_def *d)
{
	switch (d->pmodel) {
	case PM_NONE:
		return PC_NONE;
	case PM_SAMPLES:
		return PC_RAW;
	case PM_TEXT:
	case PM_TAGS:
		return PC_DICT;
	case PM_BLOB:
		return PC_BLOB;
	default:
		die("producer: unknown payload model %u", d->pmodel);
	}
}

static void account(struct chan_totals *t, const struct event *ev)
{
	t->events++;
	t->sum += ev->value;
	t->payload_bytes += ev->plen;
	if (ev->plen > 0)
		t->payload_crc += crc32c(ev->payload, ev->plen);
}

void *producer_main(void *arg)
{
	struct source *s = arg;
	struct frame_writer *fw = &s->fw;
	unsigned last_chan = UINT_MAX, last_slot = 0;
	struct event *ev = xmalloc(sizeof(*ev));
	uint32_t seq;

	frame_put_hello(fw, s->id, s->name, s->prof->name, s->prof->nchan,
			SLOT_COUNT);
	for (seq = 1; seq <= s->nevents; seq++) {
		const struct chan_def *def;
		unsigned slot;
		int bound;

		gen_next(&s->gen, ev);
		def = &s->prof->chans[ev->chan];
		if (ev->chan == last_chan) {
			/* Most events continue a burst: the channel is still
			 * the most recently used one, in the same slot. */
			slot = last_slot;
			s->slots.hits++;
		} else {
			slot = slots_get(&s->slots, ev->chan, &bound);
			if (bound) {
				frame_put_bind(fw, slot, ev->chan, def->name);
				s->binds++;
			}
			last_chan = ev->chan;
			last_slot = slot;
		}
		frame_put_event(fw, slot, seq, ev->tdelta, ev->value,
				source_coding(def), ev->payload, ev->plen);
		account(&s->tot[ev->chan], ev);
		s->payload_bytes += ev->plen;
	}
	if (slots_verify(&s->slots) != 0)
		die("%s: slot table is inconsistent", s->name);
	frame_put_eos(fw, s->nevents, s->gen.clock);
	free(ev);
	return NULL;
}
