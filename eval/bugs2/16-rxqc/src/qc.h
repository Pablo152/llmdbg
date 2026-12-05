/*
 * qc.h - observation quality checks of one station.
 */
#ifndef RXQC_QC_H
#define RXQC_QC_H

#include "decode.h"
#include "mp.h"
#include "satstat.h"

struct interruption {
	u8 sys, prn, sig;
	u32 ep;			/* first epoch without an observation */
	u32 nep;		/* logged epochs without an observation */
	u32 lock_after;		/* lock time at the next observation, s */
	int lost;		/* the receiver lost lock meanwhile */
};

struct qc {
	u32 interval_ms;
	u32 max_gap;		/* longest gap counted as an interruption, epochs */
	s64 t0;			/* time of epoch 0 */
	u32 nepochs;		/* epochs with data */
	u32 last_ep;
	u32 missing;		/* epochs missing inside the data */
	u32 repeated;		/* epochs repeated or out of order */
	u32 off_grid;		/* epoch times off the interval grid */
	u32 partial;		/* epochs from incomplete records */
	u32 dropped_obs;	/* invalid or duplicate observations */
	u32 power_fail;
	u64 nobs;
	u32 slips[XRB_NSYS];
	u32 nsat_min, nsat_max;
	struct runstat obs_per_epoch;
	u8 *have;		/* epochs with data, one bit each */
	u32 have_cap;		/* bits */
	struct sigtable sigs;
	struct vec intr;	/* struct interruption */
	struct mp_state mp;
};

void qc_init(struct qc *q, s64 t0, u32 interval_ms, u32 max_gap_s);
void qc_epoch(struct qc *q, const struct epoch *e);
void qc_finish(struct qc *q);
void qc_free(struct qc *q);

s64 qc_epoch_time(const struct qc *q, u32 ep);

#endif
