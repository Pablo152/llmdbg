/* slots.c - the writer's table of channel slots, in LRU order */
#include "slots.h"

#include <stdlib.h>

#include "util.h"

void slots_init(struct slot_cache *c, unsigned nchan)
{
	unsigned i;

	if (nchan == 0 || nchan > 0x7fff)
		die("slots: bad channel count %u", nchan);
	c->nchan = nchan;
	c->slot_of = xcalloc(nchan, sizeof(*c->slot_of));
	for (i = 0; i < nchan; i++)
		c->slot_of[i] = -1;
	for (i = 0; i < SLOT_COUNT; i++) {
		c->chan[i] = 0;
		c->prev[i] = SLOT_NIL;
		c->next[i] = SLOT_NIL;
		/* Pushed in reverse, so slot 0 is handed out first. */
		c->free_slots[i] = (uint8_t)(SLOT_COUNT - 1 - i);
	}
	c->nfree = SLOT_COUNT;
	c->mru = SLOT_NIL;
	c->lru = SLOT_NIL;
	c->hits = 0;
	c->misses = 0;
	c->evictions = 0;
}

void slots_free(struct slot_cache *c)
{
	free(c->slot_of);
	c->slot_of = NULL;
}

static void unlink_slot(struct slot_cache *c, unsigned s)
{
	uint8_t p = c->prev[s], n = c->next[s];

	if (p != SLOT_NIL)
		c->next[p] = n;
	else
		c->mru = n;
	if (n != SLOT_NIL)
		c->prev[n] = p;
	else
		c->lru = p;
	c->prev[s] = SLOT_NIL;
	c->next[s] = SLOT_NIL;
}

static void push_mru(struct slot_cache *c, unsigned s)
{
	c->prev[s] = SLOT_NIL;
	c->next[s] = c->mru;
	if (c->mru != SLOT_NIL)
		c->prev[c->mru] = (uint8_t)s;
	else
		c->lru = (uint8_t)s;
	c->mru = (uint8_t)s;
}

unsigned slots_get(struct slot_cache *c, unsigned chan, int *bound)
{
	unsigned s;

	if (chan >= c->nchan)
		die("slots: channel %u out of range", chan);
	if (c->slot_of[chan] >= 0) {
		s = (unsigned)c->slot_of[chan];
		c->hits++;
		if (c->mru != s) {
			unlink_slot(c, s);
			push_mru(c, s);
		}
		*bound = 0;
		return s;
	}

	c->misses++;
	if (c->nfree > 0) {
		s = c->free_slots[--c->nfree];
	} else {
		s = c->lru;
		unlink_slot(c, s);
		c->slot_of[c->chan[s]] = -1;
		c->evictions++;
	}
	c->chan[s] = (uint16_t)chan;
	c->slot_of[chan] = (int16_t)s;
	push_mru(c, s);
	*bound = 1;
	return s;
}

unsigned slots_used(const struct slot_cache *c)
{
	return SLOT_COUNT - c->nfree;
}

int slots_verify(const struct slot_cache *c)
{
	unsigned seen = 0, s, prev = SLOT_NIL, ch;

	for (s = c->mru; s != SLOT_NIL; s = c->next[s]) {
		if (++seen > SLOT_COUNT || c->prev[s] != prev)
			return -1;
		if (c->slot_of[c->chan[s]] != (int)s)
			return -1;
		prev = s;
	}
	if (prev != c->lru || seen != slots_used(c))
		return -1;
	for (ch = 0; ch < c->nchan; ch++) {
		int16_t t = c->slot_of[ch];

		if (t >= 0 && (t >= (int)SLOT_COUNT || c->chan[t] != ch))
			return -1;
	}
	return 0;
}
