/*
 * Material: the bill of materials of a part, costed with the unit costs of
 * its components.  Kits are phantoms: their lines are costed as if they
 * were lines of the parent.
 */
#include <string.h>

#include "costing.h"
#include "util.h"

#define MAX_KIT_DEPTH 4

struct mat_walk {
	struct costctx *cx;
	const struct cost_job *job;
	struct cost_elems acc;
	unsigned lines;
	unsigned kit_lines;
	unsigned kit_depth;
};

struct kit_walk {
	struct mat_walk *w;
	int64_t qty_e6;		/* kits per parent unit */
};

static int cost_line(struct mat_walk *w, const struct bom_rec *ln, int64_t per_parent_e6);

/* Quantity of the component, in its stock unit, per unit of whatever the line belongs to. */
static int line_quantity(struct mat_walk *w, const struct bom_rec *ln, const struct pidx_entry *comp,
                         int64_t *q_e6)
{
	const struct uom *from = uom_find(ln->uom, sizeof ln->uom);

	if (from == NULL) {
		warn("%s: line %u: unknown unit %.4s", w->job->pn, ln->seq, ln->uom);
		return -1;
	}
	if (comp->uom == NULL ||
	    uom_convert(ln->qty_e3, from, comp->uom, comp->pn, &w->cx->masses, q_e6) != 0) {
		warn("%s: line %u: cannot convert %s into the stock unit of %s", w->job->pn, ln->seq,
		     from->code, comp->pn);
		return -1;
	}
	*q_e6 = mul_div(*q_e6, E6 + ln->scrap_ppm, E6);
	return 0;
}

static int kit_line(const struct bom_rec *ln, void *arg)
{
	struct kit_walk *kw = arg;

	kw->w->kit_lines++;
	return cost_line(kw->w, ln, kw->qty_e6) == 0 ? PCAT_NEXT : COST_EFAIL;
}

static int explode_kit(struct mat_walk *w, const char *kit, int64_t qty_e6)
{
	struct kit_walk kw = { w, qty_e6 };
	int rc;

	if (w->kit_depth >= MAX_KIT_DEPTH) {
		warn("%s: kits nested too deep at %s", w->job->pn, kit);
		return -1;
	}
	w->kit_depth++;
	rc = db_bom_lines(w->cx->db, kit, kit_line, &kw);
	w->kit_depth--;
	if (rc != 0 && rc != COST_EFAIL)
		warn("%s: kit %s: %s", w->job->pn, kit, pcat_strerror(rc));
	return rc == 0 ? 0 : -1;
}

static int cost_line(struct mat_walk *w, const struct bom_rec *ln, int64_t per_parent_e6)
{
	char comp_pn[PN_LEN + 1];
	const struct pidx_entry *comp;
	struct cost_elems unit;
	int64_t q;

	if (ln->flags & BOMF_REFERENCE)
		return 0;
	field_str(comp_pn, ln->comp, sizeof ln->comp);
	comp = pidx_find(w->cx->pidx, comp_pn);
	if (comp == NULL) {
		warn("%s: line %u: unknown component %s", w->job->pn, ln->seq, comp_pn);
		return -1;
	}
	if (line_quantity(w, ln, comp, &q) < 0)
		return -1;
	if (per_parent_e6 != E6)
		q = mul_div(q, per_parent_e6, E6);
	if (comp->kind == KIND_KIT)
		return explode_kit(w, comp->pn, q);
	if (component_cost(w->cx, comp->pn, &unit) < 0)
		return -1;
	elems_add_scaled(&w->acc, &unit, q);
	w->lines++;
	return 0;
}

static int parent_line(const struct bom_rec *ln, void *arg)
{
	struct mat_walk *w = arg;

	return cost_line(w, ln, E6) == 0 ? PCAT_NEXT : COST_EFAIL;
}

int material_cost(struct costctx *cx, const struct cost_job *job, struct cost_elems *acc)
{
	struct mat_walk w;
	int rc;

	memset(&w, 0, sizeof w);
	w.cx = cx;
	w.job = job;
	rc = db_bom_lines(cx->db, job->pn, parent_line, &w);
	if (rc != 0) {
		if (rc != COST_EFAIL)
			warn("%s: reading bill of materials: %s", job->pn, pcat_strerror(rc));
		return -1;
	}
	if (w.lines == 0)
		warn("%s: made part without components", job->pn);
	elems_add(acc, &w.acc);
	cx->lines += w.lines;
	cx->kit_lines += w.kit_lines;
	return 0;
}
