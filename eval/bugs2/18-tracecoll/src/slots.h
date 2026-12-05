/* slots.h - the writer's table of channel slots
 *
 * Events name their channel by a small slot number instead of the channel
 * index.  The writer keeps the most recently used channels in the slots;
 * when a channel that is not in a slot comes up, it takes a free slot or
 * the least recently used one, and the writer tells the reader with a BIND
 * frame.
 */
#ifndef SLOTS_H
#define SLOTS_H

#include <stdint.h>

#define SLOT_COUNT	8u
#define SLOT_NIL	0xffu

struct slot_cache {
	uint16_t chan[SLOT_COUNT];	/* channel held by each slot */
	uint8_t prev[SLOT_COUNT];	/* towards the most recently used */
	uint8_t next[SLOT_COUNT];	/* towards the least recently used */
	uint8_t mru;
	uint8_t lru;
	uint8_t free_slots[SLOT_COUNT];	/* stack of unused slots */
	unsigned nfree;
	int16_t *slot_of;		/* per channel: its slot, or -1 */
	unsigned nchan;

	uint64_t hits;
	uint64_t misses;
	uint64_t evictions;
};

void slots_init(struct slot_cache *c, unsigned nchan);
void slots_free(struct slot_cache *c);

/* Slot for chan.  *bound is set to 1 if the channel was just put into the
 * slot (the caller must send a BIND before using it), else to 0. */
unsigned slots_get(struct slot_cache *c, unsigned chan, int *bound);

/* Number of slots in use. */
unsigned slots_used(const struct slot_cache *c);

/* Check the list links and the channel map; returns 0 if consistent. */
int slots_verify(const struct slot_cache *c);

#endif
