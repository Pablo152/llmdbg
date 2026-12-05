#include <stdlib.h>
#include <string.h>
#include <strings.h>

#include "plan.h"
#include "util.h"

static int add_family(const void *rec, void *arg)
{
	const struct family_rec *r = rec;
	struct plan *pl = arg;
	struct family *f = &pl->fam[r->id];

	f->defined = 1;
	field_str(f->code, r->code, sizeof r->code);
	field_str(f->name, r->name, sizeof r->name);
	return PCAT_NEXT;
}

static int add_group(const void *rec, void *arg)
{
	const struct plgrp_rec *r = rec;
	struct plan *pl = arg;
	struct plan_group *g = &pl->grp[r->id];

	g->defined = 1;
	field_str(g->name, r->name, sizeof r->name);
	g->lot = r->lot;
	return PCAT_NEXT;
}

static int add_ovh(const void *rec, void *arg)
{
	const struct ovhcl_rec *r = rec;
	struct plan *pl = arg;
	struct ovh_class *o = &pl->ovh[r->id];

	o->defined = 1;
	field_str(o->name, r->name, sizeof r->name);
	o->mat_bp = r->mat_bp;
	o->lab_bp = r->lab_bp;
	return PCAT_NEXT;
}

static int add_override(const void *rec, void *arg)
{
	const struct lotov_rec *r = rec;
	struct plan *pl = arg;
	struct lot_override *o;

	pl->ov = xrealloc(pl->ov, (pl->nov + 1) * sizeof *pl->ov);
	o = &pl->ov[pl->nov++];
	field_str(o->pn, r->pn, sizeof r->pn);
	field_str(o->reason, r->reason, sizeof r->reason);
	o->lot = r->lot;
	return PCAT_NEXT;
}

void plan_load(struct plan *pl, struct db *db)
{
	static const struct {
		const char *what;
		size_t table;
		pcat_visit fn;
	} loads[] = {
		{ "product families", offsetof(struct db, family), add_family },
		{ "planning groups", offsetof(struct db, plgrp), add_group },
		{ "overhead classes", offsetof(struct db, ovhcl), add_ovh },
		{ "lot size overrides", offsetof(struct db, lotov), add_override },
	};

	memset(pl, 0, sizeof *pl);
	for (size_t i = 0; i < sizeof loads / sizeof loads[0]; i++) {
		const pcat_table *t = *(const pcat_table *const *)(const void *)((const char *)db + loads[i].table);
		int rc = db_scan(db, t, loads[i].fn, pl);

		if (rc != 0)
			die("%s: reading %s: %s", db->path, loads[i].what, pcat_strerror(rc));
	}
}

void plan_free(struct plan *pl)
{
	free(pl->ov);
	pl->ov = NULL;
	pl->nov = 0;
}

const struct family *family_get(const struct plan *pl, unsigned id)
{
	if (id > 255 || !pl->fam[id].defined)
		return NULL;
	return &pl->fam[id];
}

int family_by_code(const struct plan *pl, const char *code)
{
	for (unsigned i = 0; i < 256; i++)
		if (pl->fam[i].defined && strcasecmp(pl->fam[i].code, code) == 0)
			return (int)i;
	return -1;
}

const struct lot_policy *plan_group_lot(const struct plan *pl, unsigned id)
{
	if (id > 255 || !pl->grp[id].defined)
		return &pl->no_policy;
	return &pl->grp[id].lot;
}

const struct ovh_class *ovh_class_get(const struct plan *pl, unsigned id)
{
	static const struct ovh_class none;

	if (id > 255 || !pl->ovh[id].defined)
		return &none;
	return &pl->ovh[id];
}

/* the overrides come in part number order from the catalogue */
const struct lot_override *lot_override_find(const struct plan *pl, const char *pn)
{
	size_t lo = 0, hi = pl->nov;

	while (lo < hi) {
		size_t mid = lo + (hi - lo) / 2;
		int c = strcmp(pl->ov[mid].pn, pn);

		if (c == 0)
			return &pl->ov[mid];
		if (c < 0)
			lo = mid + 1;
		else
			hi = mid;
	}
	return NULL;
}
