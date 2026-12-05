#include <stdlib.h>
#include <string.h>

#include "partidx.h"
#include "util.h"

static int kind_slot(char kind)
{
	switch (kind) {
	case KIND_PURCHASED:
		return 0;
	case KIND_MADE:
		return 1;
	case KIND_KIT:
		return 2;
	case KIND_FINISHED:
		return 3;
	}
	return -1;
}

static int add_part(const struct part_rec *p, void *arg)
{
	struct pidx *ix = arg;
	struct pidx_entry *e;
	int slot;

	if (ix->n == ix->cap) {
		ix->cap = ix->cap ? ix->cap * 2 : 1024;
		ix->v = xrealloc(ix->v, ix->cap * sizeof *ix->v);
	}
	e = &ix->v[ix->n];
	field_str(e->pn, p->pn, sizeof p->pn);
	field_str(e->desc, p->desc, sizeof p->desc);
	e->kind = p->kind;
	e->status = p->status;
	e->family = p->family;
	e->have_mass = 0;
	e->piece_mg = 0;
	e->uom = uom_find(p->uom, sizeof p->uom);
	if (e->uom == NULL)
		ix->unknown_uom++;
	if (ix->n > 0 && strcmp(ix->v[ix->n - 1].pn, e->pn) >= 0)
		die("part table out of order at %s", e->pn);
	slot = kind_slot(p->kind);
	if (slot < 0)
		die("part %s: unknown kind '%c'", e->pn, p->kind);
	ix->by_kind[slot]++;
	ix->n++;
	return PCAT_NEXT;
}

void pidx_load(struct pidx *ix, struct db *db)
{
	int rc;

	memset(ix, 0, sizeof *ix);
	ix->db = db;
	rc = db_part_scan(db, add_part, ix);
	if (rc != 0)
		die("%s: reading parts: %s", db->path, pcat_strerror(rc));
}

void pidx_free(struct pidx *ix)
{
	free(ix->v);
	memset(ix, 0, sizeof *ix);
}

const struct pidx_entry *pidx_find(const struct pidx *ix, const char *pn)
{
	size_t lo = 0, hi = ix->n;

	while (lo < hi) {
		size_t mid = lo + (hi - lo) / 2;
		int c = strcmp(ix->v[mid].pn, pn);

		if (c == 0)
			return &ix->v[mid];
		if (c < 0)
			lo = mid + 1;
		else
			hi = mid;
	}
	return NULL;
}

size_t pidx_count(const struct pidx *ix, char kind)
{
	int slot = kind_slot(kind);

	return slot < 0 ? 0 : ix->by_kind[slot];
}

int pidx_piece_mass(struct pidx *ix, const struct pidx_entry *e, uint32_t *mg)
{
	struct pidx_entry *m = &ix->v[e - ix->v];

	if (!m->have_mass) {
		struct part_rec rec;
		int rc = db_part_get(ix->db, m->pn, &rec);

		if (rc != 0)
			return rc;
		m->piece_mg = rec.weight_mg;
		m->have_mass = 1;
		ix->mass_reads++;
	}
	*mg = m->piece_mg;
	return 0;
}
