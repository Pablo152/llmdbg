/*
 * check.h - comparison with the receiver's own session summary.
 */
#ifndef RXQC_CHECK_H
#define RXQC_CHECK_H

#include "decode.h"
#include "qc.h"

struct mismatch {
	u8 sys, prn, sig;
	u32 ours, theirs;
};

struct check_result {
	int done;		/* the log has a summary */
	int ok;
	u32 compared;		/* signals compared */
	u32 epochs_ours, epochs_theirs;
	u64 obs_ours, obs_theirs;
	struct vec mism;	/* struct mismatch */
};

void check_init(struct check_result *c);
void check_free(struct check_result *c);
void check_station(struct check_result *c, struct qc *q, const struct rx_summary *sum);

#endif
