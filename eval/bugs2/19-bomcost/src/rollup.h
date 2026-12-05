/*
 * The two passes of a costing run: first every made part, bottom-up
 * through the bills of materials, then the finished goods.  Both iterate
 * over the part table of `db` and cost each part from its record.
 */
#ifndef ROLLUP_H
#define ROLLUP_H

#include "costing.h"
#include "levels.h"
#include "report.h"

struct rollup_stats {
	size_t made;		/* made parts costed in the first pass */
	size_t made_failed;
	size_t finished;	/* finished goods in the catalogue */
	size_t obsolete;	/* ... not costed because obsolete */
	size_t filtered;	/* ... not costed because of the family filter */
	size_t incomplete;	/* ... costed, but with errors */
};

void rollup_components(struct costctx *cx, struct db *db, const struct bom_graph *g, struct rollup_stats *rs);
void rollup_finished(struct costctx *cx, struct db *db, int family, struct report *rep,
                     struct rollup_stats *rs);

#endif
