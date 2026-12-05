/*
 * Lot sizes for costing.  Setup times and fixed order costs are spread
 * over the costing lot of a part.
 */
#ifndef LOTPOLICY_H
#define LOTPOLICY_H

#include <stdint.h>

#include "plan.h"
#include "schema.h"

/*
 * The lot policy that applies to a part: a plant override if there is one,
 * else the part's own policy if it has one, else its planning group's.
 */
const struct lot_policy *lot_policy_for(const struct plan *pl, const struct part_rec *p);

/* The costing lot of a policy, in stock units (at least 1). */
uint64_t lot_quantity(const struct lot_policy *lp);

#endif
