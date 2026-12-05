/*
 * conf.h - network configuration: expected station equipment and QC limits.
 */
#ifndef RXQC_CONF_H
#define RXQC_CONF_H

#include "types.h"

struct conf_limits {
	double completeness;	/* %, minimum */
	double mp;		/* m, maximum MP1/MP2 RMS of any system */
	double slips;		/* maximum slips per 1000 observations */
	double cn0;		/* dB-Hz, minimum mean C/N0 of a system's first signal */
	double offset;		/* m, maximum horizontal offset from the nominal position */
	u32 interruptions;	/* maximum tracking interruptions */
};

struct conf_station {
	char code[5];
	char number[17];
	char receiver[17];
	char antenna[17];
	char radome[9];
	char firmware[17];
	int line;
};

struct conf {
	char *path;
	char name[48];
	struct conf_limits lim;
	struct conf_station *st;
	size_t nst, cap;
};

void conf_init(struct conf *c);
void conf_free(struct conf *c);
int conf_load(struct conf *c, const char *path);
const struct conf_station *conf_find(const struct conf *c, const char *code);

#endif
