/*
 * Purchased parts: unit cost from the price list.
 */
#include <string.h>

#include "costing.h"
#include "lotpolicy.h"
#include "util.h"

#define MAX_BREAKS 32

struct breaks {
	struct price_rec v[MAX_BREAKS];
	unsigned n;
	unsigned dropped;
};

static int collect_break(const struct price_rec *pr, void *arg)
{
	struct breaks *b = arg;

	if (b->n == MAX_BREAKS) {
		b->dropped++;
		return PCAT_NEXT;
	}
	b->v[b->n++] = *pr;
	return PCAT_NEXT;
}

/* purchase units needed for `lot` stock units */
static uint64_t purchase_units(uint64_t lot, uint32_t conv_e3)
{
	return (lot * 1000 + conv_e3 - 1) / conv_e3;
}

/*
 * The breaks are in ascending order of quantity.  A costing lot below the
 * first break is bought at the first break's price (minimum order).
 */
static const struct price_rec *choose_break(const struct breaks *b, uint64_t lot)
{
	const struct price_rec *best = &b->v[0];

	for (unsigned i = 1; i < b->n; i++) {
		const struct price_rec *pr = &b->v[i];

		if (pr->brk_qty <= purchase_units(lot, pr->conv_e3))
			best = pr;
	}
	return best;
}

int price_purchased(struct costctx *cx, const struct part_rec *p, struct cost_elems *out, char *source)
{
	const struct lot_policy *lp = lot_policy_for(cx->plan, p);
	const struct ovh_class *oc = ovh_class_get(cx->plan, p->ovh_class);
	char pn[PN_LEN + 1];
	struct breaks b;
	int rc;

	field_str(pn, p->pn, sizeof p->pn);
	b.n = 0;
	b.dropped = 0;
	rc = db_price_breaks(cx->db, pn, collect_break, &b);
	if (rc != 0) {
		warn("%s: reading prices: %s", pn, pcat_strerror(rc));
		return -1;
	}
	if (b.dropped > 0)
		warn("%s: %u price breaks ignored", pn, b.dropped);
	for (unsigned i = 0; i < b.n; i++) {
		if (b.v[i].conv_e3 == 0) {
			warn("%s: price break %u has no unit conversion", pn, (unsigned)b.v[i].brk_qty);
			return -1;
		}
	}

	elems_zero(out);
	if (b.n == 0) {
		out->material = p->std_cost_e6;
		*source = SRC_STANDARD;
	} else {
		const struct price_rec *pr = choose_break(&b, lot_quantity(lp));
		int64_t per_unit = mul_div(pr->price_e6, 1000, pr->conv_e3);

		if (fx_to_base(cx->fx, pr->cur, per_unit, &out->material) != 0) {
			warn("%s: no exchange rate for %.4s", pn, pr->cur);
			return -1;
		}
		*source = SRC_PRICE;
	}
	out->overhead = mul_div(out->material, oc->mat_bp, 10000);
	return 0;
}
