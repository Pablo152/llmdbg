#include <string.h>

#include "costing.h"
#include "lotpolicy.h"
#include "util.h"

#define MAX_DEPTH 24

/* piece masses for unit conversions come from the part directory */
static int directory_mass(void *arg, const char *pn, uint32_t *mg)
{
	struct pidx *ix = arg;
	const struct pidx_entry *e = pidx_find(ix, pn);

	return e != NULL ? pidx_piece_mass(ix, e, mg) : -1;
}

void costctx_init(struct costctx *cx, struct db *db, const struct plan *pl, const struct wctab *wc,
                  const struct fxtab *fx, struct pidx *ix)
{
	memset(cx, 0, sizeof *cx);
	cx->db = db;
	cx->plan = pl;
	cx->wc = wc;
	cx->fx = fx;
	cx->pidx = ix;
	cx->masses.lookup = directory_mass;
	cx->masses.arg = ix;
	costtab_init(&cx->memo);
}

void costctx_free(struct costctx *cx)
{
	costtab_free(&cx->memo);
}

void job_init(struct cost_job *job, const struct part_rec *p)
{
	field_str(job->pn, p->pn, sizeof p->pn);
	job->part = p;
}

int cost_job(struct costctx *cx, const struct cost_job *job, struct cost_elems *out)
{
	struct cost_elems e;

	if (uom_find(job->part->uom, sizeof job->part->uom) == NULL) {
		warn("%s: unknown stock unit", job->pn);
		return -1;
	}
	elems_zero(&e);
	if (material_cost(cx, job, &e) < 0)
		return -1;
	if (routing_cost(cx, job, &e) < 0)
		return -1;
	elems_divide_yield(&e, job->part->yield_ppm);
	*out = e;
	return 0;
}

static int cost_part(struct costctx *cx, const struct part_rec *p, struct cost_elems *unit, char *source)
{
	struct cost_job job;

	switch (p->kind) {
	case KIND_PURCHASED:
		return price_purchased(cx, p, unit, source);
	case KIND_MADE:
	case KIND_FINISHED:
		job_init(&job, p);
		*source = SRC_ROLLUP;
		return cost_job(cx, &job, unit);
	case KIND_KIT:
		warn("%.16s: kit used as a component on its own", p->pn);
		return -1;
	}
	warn("%.16s: unknown kind '%c'", p->pn, p->kind);
	return -1;
}

/* An entry for the part already exists: its cost, or why there is none. */
static int known_cost(const struct cost_entry *e, struct cost_elems *out)
{
	if (e->state == COST_DONE) {
		*out = e->unit;
		return 0;
	}
	if (e->state == COST_PENDING)
		warn("%s: part is a component of itself", e->pn);
	return -1;
}

static int remember(struct costctx *cx, const char *pn, int rc, const struct cost_elems *unit, char source,
                    struct cost_elems *out)
{
	/* the table may have been rebuilt while the components were costed */
	struct cost_entry *e = costtab_find(&cx->memo, pn);

	if (rc != 0) {
		e->state = COST_FAILED;
		return -1;
	}
	e->state = COST_DONE;
	e->source = source;
	e->unit = *unit;
	*out = *unit;
	return 0;
}

int component_cost(struct costctx *cx, const char *pn, struct cost_elems *out)
{
	struct cost_entry *e = costtab_find(&cx->memo, pn);
	struct part_rec pr;
	struct cost_elems unit;
	char source = 0;
	int rc;

	if (e != NULL)
		return known_cost(e, out);
	if (cx->depth >= MAX_DEPTH) {
		warn("%s: bill of materials nested more than %d levels deep", pn, MAX_DEPTH);
		return -1;
	}
	costtab_add(&cx->memo, pn);
	rc = db_part_get(cx->db, pn, &pr);
	if (rc != 0) {
		warn("%s: %s", pn, pcat_strerror(rc));
		rc = -1;
	} else {
		cx->depth++;
		rc = cost_part(cx, &pr, &unit, &source);
		cx->depth--;
	}
	return remember(cx, pn, rc, &unit, source, out);
}

/* The same for a part whose record is at hand. */
int cost_component_record(struct costctx *cx, const struct part_rec *p, struct cost_elems *out)
{
	char pn[PN_LEN + 1];
	struct cost_entry *e;
	struct cost_elems unit;
	char source = 0;
	int rc;

	field_str(pn, p->pn, sizeof p->pn);
	e = costtab_find(&cx->memo, pn);
	if (e != NULL)
		return known_cost(e, out);
	costtab_add(&cx->memo, pn);
	cx->depth++;
	rc = cost_part(cx, p, &unit, &source);
	cx->depth--;
	return remember(cx, pn, rc, &unit, source, out);
}

int cost_finished(struct costctx *cx, const struct part_rec *p, struct cost_result *res)
{
	struct cost_job job;

	memset(res, 0, sizeof *res);
	field_str(res->pn, p->pn, sizeof p->pn);
	field_str(res->desc, p->desc, sizeof p->desc);
	res->family = p->family;
	res->status = p->status;
	job_init(&job, p);
	res->complete = cost_job(cx, &job, &res->unit) == 0;
	return res->complete ? 0 : -1;
}
