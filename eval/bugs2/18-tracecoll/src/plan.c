/* plan.c - layout of the memory of one source */
#include "plan.h"

#include "dict.h"
#include "producer.h"
#include "ring.h"
#include "util.h"

struct part_def {
	const char *name;
	size_t (*size)(const struct plan_cfg *c);
};

/* The ring buffer, then its spill area: a record that starts in the last
 * word of the buffer runs on past the end by all but that word. */
static size_t ring_part(const struct plan_cfg *c)
{
	return c->ring_size + RING_ALIGN_UP(c->max_rec) - RING_ALIGN;
}

static size_t dict_part(const struct plan_cfg *c)
{
	(void)c;
	return sizeof(struct dict);
}

static size_t scratch_part(const struct plan_cfg *c)
{
	return dict_bound(c->inline_max);
}

static size_t totals_part(const struct plan_cfg *c)
{
	return (size_t)c->nchan * sizeof(struct chan_totals);
}

static const struct part_def parts[PART_COUNT] = {
	[PART_RING] = { "ring", ring_part },
	[PART_DICT] = { "dict", dict_part },
	[PART_SCRATCH] = { "scratch", scratch_part },
	[PART_TOTALS] = { "totals", totals_part },
};

void plan_init(struct plan *pl, const struct plan_cfg *cfg, size_t align)
{
	size_t at = 0;
	unsigned i;

	if (!is_pow2(align))
		die("plan: alignment %zu is not a power of two", align);
	pl->cfg = *cfg;
	for (i = 0; i < PART_COUNT; i++) {
		pl->size[i] = parts[i].size(cfg);
		pl->offset[i] = at;
		at += (pl->size[i] + align - 1) & ~(align - 1);
	}
	pl->total = at;
}

const char *plan_part_name(unsigned part)
{
	return part < PART_COUNT ? parts[part].name : "?";
}
