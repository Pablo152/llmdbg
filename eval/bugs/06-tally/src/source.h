#ifndef TALLY_SOURCE_H
#define TALLY_SOURCE_H

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

#include "queue.h"

/*
 * Where the export lines come from: one or more files, or the built-in
 * generator, which produces a reproducible pseudo-random day of trading
 * for load tests.
 */
struct source {
	/* files */
	char **paths;
	int npaths;
	int cur;
	FILE *f;
	/* generator */
	uint64_t gen_total;
	uint64_t gen_done;
	uint64_t seed;
	unsigned nstores;
	/* both */
	unsigned batch_lines;
	size_t seq;
};

/* Returns the next batch, or NULL at the end of input. */
struct batch *source_next(struct source *src);

#endif
