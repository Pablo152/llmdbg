#ifndef TALLY_REPORT_H
#define TALLY_REPORT_H

#include <stdio.h>

#include "returns.h"
#include "stores.h"
#include "worker.h"

void report_stores(FILE *out, struct store_table *t);
void report_returns(FILE *out, const struct returns *r);

/*
 * Cross-checks the shared totals against the workers' private ones.
 * Prints the outcome and returns 0 if everything agrees.
 */
int report_self_check(FILE *out, struct store_table *t, const struct returns *r,
		      const struct worker *w, unsigned nworkers);

#endif
