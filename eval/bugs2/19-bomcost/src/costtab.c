#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include "costtab.h"
#include "util.h"

static uint32_t hash_pn(const char *pn)
{
	uint32_t h = 2166136261u;

	while (*pn)
		h = (h ^ (unsigned char)*pn++) * 16777619u;
	return h;
}

void costtab_init(struct costtab *ct)
{
	memset(ct, 0, sizeof *ct);
	ct->nslots = 1024;
	ct->slots = xcalloc(ct->nslots, sizeof *ct->slots);
}

void costtab_free(struct costtab *ct)
{
	free(ct->slots);
	memset(ct, 0, sizeof *ct);
}

static struct cost_entry *probe(const struct costtab *ct, const char *pn)
{
	size_t mask = ct->nslots - 1;
	size_t i = hash_pn(pn) & mask;

	while (ct->slots[i].state != 0 && strcmp(ct->slots[i].pn, pn) != 0)
		i = (i + 1) & mask;
	return &ct->slots[i];
}

struct cost_entry *costtab_find(const struct costtab *ct, const char *pn)
{
	struct cost_entry *e = probe(ct, pn);

	return e->state != 0 ? e : NULL;
}

static void grow(struct costtab *ct)
{
	struct cost_entry *old = ct->slots;
	size_t n = ct->nslots;

	ct->nslots *= 2;
	ct->slots = xcalloc(ct->nslots, sizeof *ct->slots);
	for (size_t i = 0; i < n; i++)
		if (old[i].state != 0)
			*probe(ct, old[i].pn) = old[i];
	free(old);
}

struct cost_entry *costtab_add(struct costtab *ct, const char *pn)
{
	struct cost_entry *e;

	if ((ct->used + 1) * 10 > ct->nslots * 7)
		grow(ct);
	e = probe(ct, pn);
	if (e->state == 0) {
		memset(e, 0, sizeof *e);
		field_str(e->pn, pn, PN_LEN);
		e->state = COST_PENDING;
		ct->used++;
	}
	return e;
}

void costtab_count(struct costtab *ct)
{
	memset(ct->by_source, 0, sizeof ct->by_source);
	for (size_t i = 0; i < ct->nslots; i++) {
		const struct cost_entry *e = &ct->slots[i];

		if (e->state != COST_DONE)
			continue;
		if (e->source == SRC_ROLLUP)
			ct->by_source[0]++;
		else if (e->source == SRC_PRICE)
			ct->by_source[1]++;
		else
			ct->by_source[2]++;
	}
}
