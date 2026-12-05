/*
 * In-memory directory of all parts: what the costing needs to know about a
 * component without reading its record (kind, stock unit, piece mass).
 */
#ifndef PARTIDX_H
#define PARTIDX_H

#include <stddef.h>
#include <stdint.h>

#include "db.h"
#include "uom.h"

struct pidx_entry {
	char pn[PN_LEN + 1];
	char desc[37];
	char kind;
	char status;
	uint8_t family;
	uint8_t have_mass;
	uint32_t piece_mg;	/* valid if have_mass */
	const struct uom *uom;
};

struct pidx {
	struct pidx_entry *v;
	size_t n, cap;
	size_t by_kind[4];	/* purchased, made, kits, finished */
	size_t unknown_uom;
	size_t mass_reads;
	struct db *db;		/* where details are read from */
};

void pidx_load(struct pidx *ix, struct db *db);
void pidx_free(struct pidx *ix);
const struct pidx_entry *pidx_find(const struct pidx *ix, const char *pn);
size_t pidx_count(const struct pidx *ix, char kind);

/*
 * Mass of one piece of a part, for BOM lines that give a mass for a part
 * counted in pieces or the other way round.  Few parts need it, so it is
 * read from the part's record the first time it is asked for, and kept.
 */
int pidx_piece_mass(struct pidx *ix, const struct pidx_entry *e, uint32_t *mg);

#endif
