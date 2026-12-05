/*
 * Standard cost roll-up.
 *
 * The unit cost of a part has four elements (material, labour, machine,
 * overhead) and is rolled up element by element: a made part gets the
 * elements of its components, times the quantity used, plus the labour,
 * machine time and overhead of its own operations, all divided by its
 * yield.  Purchased parts are priced from the price list at the price break
 * that matches their costing lot.
 */
#ifndef COSTING_H
#define COSTING_H

#include <stdint.h>

#include "costtab.h"
#include "db.h"
#include "fx.h"
#include "money.h"
#include "partidx.h"
#include "plan.h"
#include "uom.h"
#include "workctr.h"

/* returned by catalogue callbacks that gave up on a part */
#define COST_EFAIL (-100)

struct costctx {
	struct db *db;
	const struct plan *plan;
	const struct wctab *wc;
	const struct fxtab *fx;
	struct pidx *pidx;
	struct costtab memo;
	struct piece_mass_source masses;
	unsigned depth;
	unsigned long long lines;	/* BOM lines costed */
	unsigned long long kit_lines;	/* of which exploded from kits */
	unsigned long long operations;
};

/* The part being costed. */
struct cost_job {
	char pn[PN_LEN + 1];
	const struct part_rec *part;	/* its catalogue record */
};

struct cost_result {
	char pn[PN_LEN + 1];
	char desc[37];
	uint8_t family;
	char status;
	int complete;
	struct cost_elems unit;
};

void costctx_init(struct costctx *cx, struct db *db, const struct plan *pl, const struct wctab *wc,
                  const struct fxtab *fx, struct pidx *ix);
void costctx_free(struct costctx *cx);

void job_init(struct cost_job *job, const struct part_rec *p);
int cost_job(struct costctx *cx, const struct cost_job *job, struct cost_elems *out);

/* Unit cost of a component by part number, worked out once and remembered. */
int component_cost(struct costctx *cx, const char *pn, struct cost_elems *out);
int cost_component_record(struct costctx *cx, const struct part_rec *p, struct cost_elems *out);

/* Unit cost of a finished good. */
int cost_finished(struct costctx *cx, const struct part_rec *p, struct cost_result *res);

/* material.c */
int material_cost(struct costctx *cx, const struct cost_job *job, struct cost_elems *acc);

/* routing.c */
int routing_cost(struct costctx *cx, const struct cost_job *job, struct cost_elems *acc);

/* purchase.c */
int price_purchased(struct costctx *cx, const struct part_rec *p, struct cost_elems *out, char *source);

#endif
