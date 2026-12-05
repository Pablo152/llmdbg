/*
 * limits.h - findings: stations outside the network's QC limits or with
 * equipment other than configured.
 */
#ifndef RXQC_LIMITS_H
#define RXQC_LIMITS_H

#include "conf.h"
#include "station.h"

struct finding {
	char code[5];
	char text[112];
};

void limits_check(const struct conf *c, struct station *const *st, size_t n,
		  struct vec *out);

#endif
