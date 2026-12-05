/* plan.h - layout of the memory of one source
 *
 * A source's long-lived memory is one arena; the plan lists what goes into
 * it, in order, and how big each part is for a given configuration.
 */
#ifndef PLAN_H
#define PLAN_H

#include <stddef.h>

enum plan_part {
	PART_RING,		/* ring buffer and its spill area */
	PART_DICT,		/* the writer's word dictionary */
	PART_SCRATCH,		/* coded text of one event */
	PART_TOTALS,		/* the source's own per-channel totals */
	PART_COUNT,
};

struct plan_cfg {
	size_t ring_size;
	size_t max_rec;		/* longest record in the ring */
	size_t inline_max;	/* longest payload coded into an EVENT */
	unsigned nchan;
};

struct plan {
	struct plan_cfg cfg;
	size_t size[PART_COUNT];
	size_t offset[PART_COUNT];
	size_t total;
};

void plan_init(struct plan *pl, const struct plan_cfg *cfg, size_t align);
const char *plan_part_name(unsigned part);

#endif
