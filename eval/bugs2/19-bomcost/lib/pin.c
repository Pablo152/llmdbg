/*
 * Pins.  The page of a record handed to a callback is kept in the cache
 * while the callback runs, so that the callback can call the library again
 * and still use its record.  A handle holds at most pin_limit pins; when a
 * new callback needs one, the oldest pin is given up.
 */
#include <stdlib.h>

#include "pcat_int.h"

static void give_up_oldest(struct pcat *st)
{
	for (unsigned i = 0; i < st->pin_depth; i++) {
		struct pin_slot *s = &st->pin_stack[i];

		if (s->held) {
			s->held = 0;
			st->cache.frames[s->frame].pins--;
			st->pins_held--;
			st->stats.pins_given_up++;
			return;
		}
	}
}

/*
 * Pins the cached page `page` for a callback that is about to run; *slot
 * is passed to pcat__unpin() when it has returned.
 */
int pcat__pin(struct pcat *st, const uint8_t *page, unsigned *slot)
{
	struct pin_slot *s;

	if (st->pin_depth == st->pin_cap) {
		unsigned cap = st->pin_cap ? 2 * st->pin_cap : 16;
		struct pin_slot *v = realloc(st->pin_stack, cap * sizeof *v);

		if (v == NULL)
			return PCAT_ENOMEM;
		st->pin_stack = v;
		st->pin_cap = cap;
	}
	s = &st->pin_stack[st->pin_depth];
	s->frame = (uint32_t)((size_t)(page - st->cache.arena) / st->page_size);
	s->held = 0;
	if (st->pin_limit > 0) {
		if (st->pins_held == st->pin_limit)
			give_up_oldest(st);
		s->held = 1;
		st->cache.frames[s->frame].pins++;
		st->pins_held++;
		st->stats.pins++;
	}
	*slot = st->pin_depth++;
	return 0;
}

void pcat__unpin(struct pcat *st, unsigned slot)
{
	struct pin_slot *s = &st->pin_stack[slot];

	if (s->held) {
		st->cache.frames[s->frame].pins--;
		st->pins_held--;
	}
	st->pin_depth = slot;
}

int pcat_set_pins(pcat *st, unsigned pins)
{
	if (st == NULL || st->pin_depth != 0)
		return PCAT_EINVAL;
	if ((size_t)pins + PCAT_MIN_FREE > st->cache.nframes)
		return PCAT_EINVAL;
	st->pin_limit = pins;
	st->stats.pin_limit = pins;
	return 0;
}
