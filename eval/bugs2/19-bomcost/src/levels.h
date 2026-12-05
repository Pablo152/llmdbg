/*
 * The product structure as a graph over the part directory: which parts
 * use which, and the low-level code of every part (the deepest level at
 * which it occurs in any bill of materials; finished goods are level 0).
 */
#ifndef LEVELS_H
#define LEVELS_H

#include <stddef.h>
#include <stdint.h>

#include "db.h"
#include "partidx.h"

struct bom_graph {
	size_t nparts;
	uint32_t *child_start;	/* children of part i: child[child_start[i] .. child_start[i + 1]) */
	uint32_t *child;
	uint32_t *parent_start;
	uint32_t *parent;
	uint16_t *llc;
	unsigned max_llc;
	unsigned max_kit_llc;	/* deepest low-level code of a kit */
	size_t edges;
	size_t reference_lines;	/* lines not costed (drawing references) */
};

void graph_build(struct bom_graph *g, struct db *db, const struct pidx *ix);
void graph_free(struct bom_graph *g);

/* How deep catalogue iterations nest while a finished good is costed. */
unsigned graph_nesting(const struct bom_graph *g);

#endif
