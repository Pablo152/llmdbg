#include "lotpolicy.h"
#include "util.h"

static int has_policy(const struct lot_policy *lp)
{
	return lp->std_qty != 0 || lp->min_qty != 0;
}

const struct lot_policy *lot_policy_for(const struct plan *pl, const struct part_rec *p)
{
	char pn[PN_LEN + 1];
	const struct lot_override *ov;

	field_str(pn, p->pn, sizeof p->pn);
	ov = lot_override_find(pl, pn);
	if (ov != NULL)
		return &ov->lot;
	if (has_policy(&p->lot))
		return &p->lot;
	return plan_group_lot(pl, p->plan_group);
}

uint64_t lot_quantity(const struct lot_policy *lp)
{
	uint64_t q = lp->std_qty > lp->min_qty ? lp->std_qty : lp->min_qty;

	if (lp->mult > 1)
		q = (q + lp->mult - 1) / lp->mult * lp->mult;
	return q > 0 ? q : 1;
}
