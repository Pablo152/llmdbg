/*
 * report.h - the text report.
 */
#ifndef RXQC_REPORT_H
#define RXQC_REPORT_H

#include <stdio.h>

#include "conf.h"
#include "station.h"

struct report_opts {
	int stations;		/* per-station sections */
	int signals;		/* per-signal tables in them */
	int max_list;		/* longest list of interruptions or mismatches */
};

void report_station(FILE *out, const struct station *st, const struct report_opts *o);
void report_network(FILE *out, struct station *const *st, size_t n,
		    const struct report_opts *o);
void report_checks(FILE *out, struct station *const *st, size_t n,
		   const struct report_opts *o);
void report_findings(FILE *out, const struct conf *c, const struct vec *findings);
void report_logstats(FILE *out, const struct station *st);

#endif
