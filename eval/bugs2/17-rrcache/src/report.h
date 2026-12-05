/* The replay report. */
#ifndef RRC_REPORT_H
#define RRC_REPORT_H

#include <stdint.h>
#include <stdio.h>

#include "cache.h"
#include "ingest.h"

struct run_info {
	const char *path;
	unsigned long records;
	unsigned long malformed;
	uint64_t first_ms, last_ms;
	unsigned top;
	struct ingest_stats is;
	struct verify v;
};

void report_print(FILE *out, const struct cache *c, const struct run_info *ri);
/* Prints the verification result; returns the number of differing answers. */
unsigned long report_verify(FILE *out, const struct run_info *ri);

#endif
