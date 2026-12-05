/*
 * Unit costs of components that have been worked out, by part number.
 *
 * Entries live in an open-addressing table that is rebuilt when it fills
 * up, so a pointer returned by costtab_find() or costtab_add() is only
 * good until the next costtab_add().
 */
#ifndef COSTTAB_H
#define COSTTAB_H

#include <stddef.h>

#include "money.h"
#include "schema.h"

enum cost_state {
	COST_PENDING = 1,	/* being worked out (used to detect cycles) */
	COST_DONE = 2,
	COST_FAILED = 3,
};

/* where a unit cost came from */
enum cost_source {
	SRC_ROLLUP = 'R',	/* made part: components and routing */
	SRC_PRICE = 'P',	/* purchased part: price list */
	SRC_STANDARD = 'S',	/* purchased part without prices: frozen standard */
};

struct cost_entry {
	char pn[PN_LEN + 1];
	unsigned char state;
	char source;
	struct cost_elems unit;
};

struct costtab {
	struct cost_entry *slots;
	size_t nslots;		/* power of two */
	size_t used;
	size_t by_source[3];
};

void costtab_init(struct costtab *ct);
void costtab_free(struct costtab *ct);
struct cost_entry *costtab_find(const struct costtab *ct, const char *pn);
struct cost_entry *costtab_add(struct costtab *ct, const char *pn);
void costtab_count(struct costtab *ct);

#endif
