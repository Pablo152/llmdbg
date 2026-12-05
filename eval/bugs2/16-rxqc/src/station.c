/*
 * station.c - read one station's log and feed the checks.
 */
#include <inttypes.h>
#include <stdlib.h>
#include <string.h>

#include "gtime.h"
#include "station.h"
#include "util.h"

/* Interval assumed when a log has no station record */
#define DEFAULT_INTERVAL_MS 30000

static void start_qc(struct station *st, s64 t0, u32 interval_ms, u32 max_gap_s)
{
	qc_init(&st->qc, t0, interval_ms, max_gap_s);
	st->have_qc = 1;
}

static void handle_epoch(struct station *st, const struct xrb_rec *rec,
			 struct epoch *ep, u32 max_gap_s)
{
	if (decode_epoch(rec, ep) < 0) {
		st->undecodable++;
		return;
	}
	st->n_epoch++;
	if (!st->have_qc) {
		note("%s: no station record before the first epoch", st->path);
		start_qc(st, ep->t, DEFAULT_INTERVAL_MS, max_gap_s);
	}
	if (st->n_epoch == 1 || ep->t < st->t_first)
		st->t_first = ep->t;
	if (ep->t > st->t_last)
		st->t_last = ep->t;
	qc_epoch(&st->qc, ep);
}

static void handle_record(struct station *st, const struct xrb_rec *rec,
			  struct epoch *ep, u32 max_gap_s)
{
	const struct xrb_rec_info *ri = xrb_rec_lookup(rec->type);
	struct pvt_fix fx;
	struct rx_status rs;
	struct rx_event ev;

	if (!ri) {
		st->rst.unknown++;
		return;
	}
	if (rec->full_len < ri->min_len || (ri->max_len && rec->full_len > ri->max_len)) {
		st->bad_length++;
		note("%s: %s record at page %llu offset %u has %u bytes", st->path, ri->name,
		     (unsigned long long)(rec->ref >> 16), (unsigned)(rec->ref & 0xffff),
		     rec->full_len);
		return;
	}

	switch (rec->type) {
	case XRB_REC_STATION:
		if (st->have_info)
			break;
		if (decode_station(rec, &st->info) < 0) {
			st->undecodable++;
			break;
		}
		st->have_info = 1;
		if (!st->have_qc)
			start_qc(st, gps_ms(st->info.week, st->info.tow_start_ms),
				 st->info.interval_ms, max_gap_s);
		break;
	case XRB_REC_EPOCH:
		handle_epoch(st, rec, ep, max_gap_s);
		break;
	case XRB_REC_PVT:
		if (decode_pvt(rec, &fx) < 0) {
			st->undecodable++;
			break;
		}
		st->n_pvt++;
		pvt_add(&st->pvt, &fx);
		break;
	case XRB_REC_STATUS:
		if (decode_status(rec, &rs) < 0) {
			st->undecodable++;
			break;
		}
		st->n_status++;
		rx_status_add(&st->rx, &rs);
		break;
	case XRB_REC_EVENT:
		if (decode_event(rec, &ev) < 0) {
			st->undecodable++;
			break;
		}
		st->n_event++;
		rx_event_add(&st->rx, &ev);
		break;
	case XRB_REC_SUMMARY:
		if (decode_summary(rec, &st->sum) < 0) {
			st->undecodable++;
			break;
		}
		st->n_summary++;
		st->have_sum = 1;
		break;
	default:
		break;
	}
}

int station_load(struct station *st, const char *path, u32 max_gap_s)
{
	struct xrb_file f;
	struct xrb_reader r;
	struct xrb_rec rec;
	struct epoch ep;
	int rc;

	memset(st, 0, sizeof *st);
	st->path = xstrdup(path);
	pvt_init(&st->pvt);
	rx_init(&st->rx);
	summary_init(&st->sum);
	check_init(&st->chk);

	if (xrb_open(&f, path) < 0)
		return -1;
	memcpy(st->code, f.station, sizeof st->code);
	st->blk_size = f.blk_size;

	xrb_reader_init(&r, &f);
	epoch_init(&ep);
	while ((rc = xrb_next(&r, &rec)) > 0)
		handle_record(st, &rec, &ep, max_gap_s);
	st->rst.records = r.st.records;
	st->rst.split = r.st.split;
	st->rst.partial = r.st.partial;
	st->rst.orphan_parts = r.st.orphan_parts;
	st->rst.resumed = r.st.resumed;
	st->rst.bad_parts = r.st.bad_parts;
	st->rst.bad_records = r.st.bad_records;
	st->bst = f.st;
	st->order_pages[0] = (u64)f.seen_order[XRB_ORDER_LITTLE];
	st->order_pages[1] = (u64)f.seen_order[XRB_ORDER_BIG];
	epoch_free(&ep);
	xrb_reader_free(&r);
	xrb_close(&f);
	if (rc < 0)
		return -1;

	if (st->have_qc) {
		qc_finish(&st->qc);
		pvt_finish(&st->pvt, st->have_info ? st->info.approx : NULL);
		if (st->have_sum)
			check_station(&st->chk, &st->qc, &st->sum);
	}
	st->loaded = 1;
	return 0;
}

void station_free(struct station *st)
{
	if (st->have_qc)
		qc_free(&st->qc);
	pvt_free(&st->pvt);
	rx_free(&st->rx);
	summary_free(&st->sum);
	check_free(&st->chk);
	free(st->path);
	st->path = NULL;
}

s64 station_expected_epochs(const struct station *st)
{
	if (st->have_info && st->info.interval_ms > 0 && st->info.duration_s > 0)
		return (s64)st->info.duration_s * 1000 / st->info.interval_ms;
	if (st->have_qc && st->qc.nepochs > 0)
		return (s64)st->qc.last_ep + 1;
	return 0;
}
