/*
 * station.h - everything known about one station's log.
 */
#ifndef RXQC_STATION_H
#define RXQC_STATION_H

#include "check.h"
#include "decode.h"
#include "pvt.h"
#include "qc.h"
#include "reader.h"
#include "rxstat.h"

struct station {
	char code[5];
	char *path;
	int loaded;
	u32 blk_size;
	u64 order_pages[2];	/* pages with little- and big-endian records */
	int have_info;
	struct station_info info;
	struct xrb_blkstats bst;
	struct xrb_rdstats rst;
	u32 undecodable;	/* records that failed to decode */
	u32 bad_length;		/* records too short or too long for their type */
	u32 n_epoch, n_pvt, n_status, n_event, n_summary;
	int have_qc;
	struct qc qc;
	s64 t_first, t_last;	/* first and last epoch */
	struct pvt_stats pvt;
	struct rx_stats rx;
	int have_sum;
	struct rx_summary sum;
	struct check_result chk;
};

int station_load(struct station *st, const char *path, u32 max_gap_s);
void station_free(struct station *st);
s64 station_expected_epochs(const struct station *st);

#endif
