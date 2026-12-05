#include <limits.h>
#include <string.h>

#include "rollup.h"
#include "util.h"

struct made_walk {
	struct costctx *cx;
	const struct bom_graph *g;
	struct rollup_stats *rs;
	unsigned level;
};

static unsigned part_level(const struct made_walk *mw, const struct part_rec *p)
{
	char pn[PN_LEN + 1];
	const struct pidx_entry *e;

	field_str(pn, p->pn, sizeof p->pn);
	e = pidx_find(mw->cx->pidx, pn);
	return e != NULL ? mw->g->llc[e - mw->cx->pidx->v] : UINT_MAX;
}

static int made_part(const struct part_rec *p, void *arg)
{
	struct made_walk *mw = arg;
	struct cost_elems unit;

	if (p->kind != KIND_MADE || part_level(mw, p) != mw->level)
		return PCAT_NEXT;
	if (cost_component_record(mw->cx, p, &unit) == 0)
		mw->rs->made++;
	else
		mw->rs->made_failed++;
	return PCAT_NEXT;
}

/*
 * Level by level, deepest first, so that the components of a part are
 * normally costed before the part itself.
 */
void rollup_components(struct costctx *cx, struct db *db, const struct bom_graph *g, struct rollup_stats *rs)
{
	struct made_walk mw = { cx, g, rs, 0 };

	for (unsigned lvl = g->max_llc + 1; lvl-- > 0;) {
		int rc;

		mw.level = lvl;
		rc = db_part_scan(db, made_part, &mw);
		if (rc != 0)
			die("%s: reading parts: %s", db->path, pcat_strerror(rc));
	}
}

struct finished_walk {
	struct costctx *cx;
	struct report *rep;
	struct rollup_stats *rs;
	int family;
};

static int finished_part(const struct part_rec *p, void *arg)
{
	struct finished_walk *fw = arg;
	struct cost_result res;

	if (p->kind != KIND_FINISHED)
		return PCAT_NEXT;
	fw->rs->finished++;
	if (p->status == 'O') {
		fw->rs->obsolete++;
		return PCAT_NEXT;
	}
	if (fw->family >= 0 && p->family != fw->family) {
		fw->rs->filtered++;
		return PCAT_NEXT;
	}
	if (cost_finished(fw->cx, p, &res) != 0)
		fw->rs->incomplete++;
	report_add(fw->rep, &res);
	return PCAT_NEXT;
}

void rollup_finished(struct costctx *cx, struct db *db, int family, struct report *rep,
                     struct rollup_stats *rs)
{
	struct finished_walk fw = { cx, rep, rs, family };
	int rc = db_part_scan(db, finished_part, &fw);

	if (rc != 0)
		die("%s: reading parts: %s", db->path, pcat_strerror(rc));
}
