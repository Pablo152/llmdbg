/*
 * Own operations of a made part: labour, machine time and their overhead.
 * Setup time is spread over the costing lot.
 */
#include <string.h>

#include "costing.h"
#include "lotpolicy.h"
#include "util.h"

struct op_walk {
	struct costctx *cx;
	const struct cost_job *job;
	uint64_t lot;
	struct cost_elems acc;
	int64_t labour;
	unsigned ops;
};

/*
 * Times are in millionths of a minute per piece; rates are per hour in
 * hundredths, crews in hundredths of a person.
 */
static int add_operation(const struct oper_rec *op, void *arg)
{
	struct op_walk *w = arg;
	const struct workctr *wc;
	int64_t t, labour, machine;

	if (op->flags & OPF_INACTIVE)
		return PCAT_NEXT;
	wc = wc_find(w->cx->wc, op->wc);
	if (wc == NULL) {
		warn("%s: operation %u: unknown work centre %.8s", w->job->pn, op->opno, op->wc);
		return COST_EFAIL;
	}
	t = div_round((wide_t)op->setup_cmin * 10000, (wide_t)w->lot) + (int64_t)op->run_mmin * 1000;
	t = mul_div(t, 10000, wc->eff_bp);
	labour = div_round((wide_t)t * op->crew_e2 * wc->labour_e2, 600000);
	machine = mul_div(t, wc->machine_e2, 6000);

	w->acc.labour += labour;
	w->acc.machine += machine;
	w->acc.overhead += mul_div(labour, wc->ovh_bp, 10000);
	w->acc.material += op->osp_e6;
	w->labour += labour;
	w->ops++;
	return PCAT_NEXT;
}

int routing_cost(struct costctx *cx, const struct cost_job *job, struct cost_elems *acc)
{
	const struct ovh_class *oc = ovh_class_get(cx->plan, job->part->ovh_class);
	struct op_walk w;
	int rc;

	memset(&w, 0, sizeof w);
	w.cx = cx;
	w.job = job;
	w.lot = lot_quantity(lot_policy_for(cx->plan, job->part));
	rc = db_operations(cx->db, job->pn, add_operation, &w);
	if (rc != 0) {
		if (rc != COST_EFAIL)
			warn("%s: reading routing: %s", job->pn, pcat_strerror(rc));
		return -1;
	}
	w.acc.overhead += mul_div(w.labour, oc->lab_bp, 10000);
	elems_add(acc, &w.acc);
	cx->operations += w.ops;
	return 0;
}
