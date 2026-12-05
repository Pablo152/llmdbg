#ifndef LOGSTAT_REPORT_H
#define LOGSTAT_REPORT_H

#include <stdio.h>

#include "reqlog.h"

struct report_opts {
	const char *title;       /* usually the input file name */
	unsigned top;            /* rows in the "top" tables */
	unsigned min_requests;   /* endpoints with fewer requests are left out of
				    the latency table */
	int show_clients;
	int show_hours;
};

void report_print(FILE *out, const struct reqlog *log,
		  const struct report_opts *opts);

#endif
