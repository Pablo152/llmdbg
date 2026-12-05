/*
 * The finished goods cost report.
 */
#ifndef REPORT_H
#define REPORT_H

#include <stddef.h>
#include <stdio.h>

#include "costing.h"
#include "plan.h"

struct report {
	struct cost_result *v;
	size_t n, cap;
	const struct plan *plan;
	int summary_only;
	char currency[CUR_LEN + 1];
	int64_t rate_e9;	/* base currency per unit of `currency` */
};

void report_init(struct report *r, const struct plan *pl, int summary_only);
void report_set_currency(struct report *r, const char *cur, int64_t rate_e9);
void report_add(struct report *r, const struct cost_result *res);
void report_print(struct report *r, FILE *out);
int report_write_csv(struct report *r, FILE *out);
void report_free(struct report *r);

#endif
