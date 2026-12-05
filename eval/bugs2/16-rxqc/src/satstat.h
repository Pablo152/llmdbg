/*
 * satstat.h - per satellite and signal tracking statistics.
 */
#ifndef RXQC_SATSTAT_H
#define RXQC_SATSTAT_H

#include "util.h"

struct sigstat {
	u8 sys, prn, sig;
	u8 used;
	u32 nobs;		/* epochs with an observation */
	u32 npr, ncp;		/* ... with pseudorange / carrier phase */
	u32 first_ep, last_ep;	/* epoch numbers */
	u32 last_lock;		/* lock time at last_ep, s */
	u32 slips;		/* lock-time resets and LLI flags */
	u32 intr;		/* short tracking interruptions */
	u32 passes;		/* tracking arcs separated by long gaps */
	struct runstat cn0;
};

struct sigtable {
	struct sigstat *slot;
	u32 cap;		/* power of two */
	u32 n;
	struct sigstat *last;	/* most recent lookup */
};

void st_init(struct sigtable *t);
void st_free(struct sigtable *t);
struct sigstat *st_get(struct sigtable *t, int sys, int prn, int sig);
struct sigstat *st_find(struct sigtable *t, int sys, int prn, int sig);
size_t st_sorted(const struct sigtable *t, struct sigstat ***out);

#endif
