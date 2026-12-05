/*
 * report.c - the text report.
 */
#include <inttypes.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>

#include "gnss.h"
#include "gtime.h"
#include "limits.h"
#include "report.h"

#define RAD2DEG (180.0 / 3.14159265358979323846)

static void put_sat(char *buf, size_t n, int sys, int prn, int sig)
{
	char sat[8];

	sat_name(sat, sizeof sat, sys, prn);
	snprintf(buf, n, "%s %s", sat, sig_name(sys, sig));
}

static const char *percent(char *buf, size_t n, s64 part, s64 whole)
{
	if (whole <= 0)
		snprintf(buf, n, "-");
	else
		snprintf(buf, n, "%.1f %%", 100.0 * (double)part / (double)whole);
	return buf;
}

static void line_receiver(FILE *out, const struct station *st)
{
	const struct station_info *si = &st->info;

	fprintf(out, "  Receiver     %s  #%s  firmware %s\n", si->receiver,
		si->rx_serial, si->firmware);
	fprintf(out, "  Antenna      %s %s  (up %.4f m, east %.4f m, north %.4f m)\n",
		si->antenna, si->radome[0] ? si->radome : "NONE",
		si->ant_delta[0], si->ant_delta[1], si->ant_delta[2]);
}

static void line_log(FILE *out, const struct station *st)
{
	fprintf(out, "  Log          %s, %llu pages of %u bytes\n", basename_of(st->path),
		(unsigned long long)st->bst.blocks, st->blk_size);
}

static void line_session(FILE *out, const struct station *st)
{
	char a[32], b[32], c[32];
	struct cal cal;
	s64 t0 = st->qc.t0;

	if (st->have_info) {
		s64 t1 = t0 + (s64)st->info.duration_s * 1000 - st->info.interval_ms;

		fmt_datetime(a, sizeof a, t0);
		fmt_hms(b, sizeof b, t1);
		ms_to_cal(t0, &cal);
		fprintf(out, "  Session      %s .. %s GPST  (week %u, day %03d), interval %u s\n",
			a, b, gps_week_of(t0), cal.doy, st->info.interval_ms / 1000);
	} else {
		fmt_datetime(a, sizeof a, st->t_first);
		fmt_hms(b, sizeof b, st->t_last);
		fprintf(out, "  Session      %s .. %s GPST (no station record)\n", a, b);
	}
	fmt_datetime(c, sizeof c, gps_to_utc(t0));
	fprintf(out, "               starts %s UTC (GPS-UTC %d s)\n", c,
		gps_utc_offset(t0));
}

static void line_epochs(FILE *out, const struct station *st)
{
	const struct qc *q = &st->qc;
	s64 expected = station_expected_epochs(st);
	char pc[16];

	fprintf(out, "  Epochs       %u of %lld (%s)", q->nepochs, (long long)expected,
		percent(pc, sizeof pc, q->nepochs, expected));
	if (q->missing)
		fprintf(out, ", %u missing inside the data", q->missing);
	if (q->repeated)
		fprintf(out, ", %u repeated", q->repeated);
	if (q->power_fail)
		fprintf(out, ", %u after a power failure", q->power_fail);
	fputc('\n', out);
	if (q->nepochs > 0)
		fprintf(out, "  Tracking     %u..%u satellites, %.1f observations per epoch (sd %.1f, %.0f..%.0f)\n",
			q->nsat_min, q->nsat_max, q->obs_per_epoch.mean,
			rs_sd(&q->obs_per_epoch), q->obs_per_epoch.min, q->obs_per_epoch.max);
	if (st->rx.nstatus > 0) {
		int sys;

		fprintf(out, "               receiver status lists");
		for (sys = 0; sys < XRB_NSYS; sys++)
			if (st->rx.trk_seen[sys])
				fprintf(out, " %s %d", sys_name(sys), rx_tracked(&st->rx, sys));
		fprintf(out, " satellites tracked\n");
	}
	if (q->off_grid || q->dropped_obs)
		fprintf(out, "  Anomalies    %u epochs off the %u s grid, %u invalid observations\n",
			q->off_grid, q->interval_ms / 1000, q->dropped_obs);
}

static void line_position(FILE *out, const struct station *st)
{
	const struct pvt_stats *p = &st->pvt;
	double lat, lon;
	int k;

	if (!p->have_mean) {
		fprintf(out, "  Position     no fixes (%u PVT records)\n", p->total);
		return;
	}
	lat = p->lat * RAD2DEG;
	lon = p->lon * RAD2DEG;
	fprintf(out, "  Position     %.7f %c  %.7f %c  h %.3f m  (%zu fixes, sd E %.2f N %.2f U %.2f m)\n",
		fabs(lat), lat >= 0 ? 'N' : 'S', fabs(lon), lon >= 0 ? 'E' : 'W', p->hgt,
		p->fixes.n, p->sd_enu[0], p->sd_enu[1], p->sd_enu[2]);
	fprintf(out, "               fix types:");
	for (k = XRB_FIX_SINGLE; k <= XRB_FIX_RTK_FIXED; k++)
		if (p->by_fix[k])
			fprintf(out, " %s %u", xrb_fix_name((u8)k), p->by_fix[k]);
	if (p->by_fix[XRB_FIX_NONE])
		fprintf(out, ", %u without a fix", p->by_fix[XRB_FIX_NONE]);
	fputc('\n', out);
	if (p->have_offset)
		fprintf(out, "               mean - nominal: E %+.2f N %+.2f U %+.2f m, PDOP %.1f, %.1f satellites\n",
			p->offset_enu[0], p->offset_enu[1], p->offset_enu[2], p->pdop.mean,
			p->nsv.mean);
}

static void line_health(FILE *out, const struct station *st)
{
	const struct rx_stats *rx = &st->rx;
	char up[32];
	size_t i;

	if (rx->nstatus == 0) {
		fprintf(out, "  Health       no status records\n");
	} else {
		fmt_duration(up, sizeof up, (s64)rx->max_uptime * 1000);
		fprintf(out, "  Health       %.1f..%.1f C, %.2f..%.2f V, antenna %.0f mA, up %s",
			rx->temp.min, rx->temp.max, rx->supply.min, rx->supply.max,
			rx->ant_current.mean, up);
		if (rx->restarts)
			fprintf(out, ", %u restart%s", rx->restarts, rx->restarts == 1 ? "" : "s");
		if (rx->ant_faults)
			fprintf(out, ", antenna fault in %u report%s", rx->ant_faults,
				rx->ant_faults == 1 ? "" : "s");
		if (rx->overtemp)
			fprintf(out, ", over temperature in %u report%s", rx->overtemp,
				rx->overtemp == 1 ? "" : "s");
		fputc('\n', out);
	}
	for (i = 0; i < rx->events.n; i++) {
		const struct rx_event *ev = vec_at(&rx->events, i);
		char t[16];

		fmt_hms(t, sizeof t, ev->t);
		fprintf(out, "  Event        %s %s", t, xrb_event_name(ev->code));
		if (ev->text[0])
			fprintf(out, ": %s", ev->text);
		fputc('\n', out);
	}
}

struct sys_line {
	u32 sats;
	u64 obs;
	u32 intr;
	u32 nsig_seen[8];
	struct runstat cn0[8];
};

static void collect_systems(const struct station *st, struct sys_line *sl)
{
	struct sigstat **v;
	size_t n, i;
	int last_sat = -1;

	memset(sl, 0, XRB_NSYS * sizeof *sl);
	for (i = 0; i < XRB_NSYS; i++) {
		int k;

		for (k = 0; k < 8; k++)
			rs_init(&sl[i].cn0[k]);
	}
	n = st_sorted(&st->qc.sigs, &v);
	for (i = 0; i < n; i++) {
		const struct sigstat *s = v[i];
		struct sys_line *l = &sl[s->sys];
		int idx = sat_index(s->sys, s->prn);

		if (idx != last_sat) {
			l->sats++;
			last_sat = idx;
		}
		l->obs += s->nobs;
		l->intr += s->intr;
		if (s->sig < 8) {
			l->nsig_seen[s->sig]++;
			rs_merge(&l->cn0[s->sig], &s->cn0);
		}
	}
	free(v);
}

static void fmt_mp(char *buf, size_t n, double v)
{
	if (isnan(v))
		snprintf(buf, n, "%6s", "-");
	else
		snprintf(buf, n, "%6.2f", v);
}

static void table_systems(FILE *out, const struct station *st)
{
	struct sys_line sl[XRB_NSYS];
	int sys;

	collect_systems(st, sl);
	fprintf(out, "  System  Sats     Obs  Slips  Intr    MP1    MP2  Mean C/N0 (dB-Hz)\n");
	for (sys = 0; sys < XRB_NSYS; sys++) {
		const struct sys_info *si = sys_get(sys);
		char m1[16], m2[16];
		int k;

		if (sl[sys].sats == 0)
			continue;
		fmt_mp(m1, sizeof m1, mp_rms(&st->qc.mp, sys, 0));
		fmt_mp(m2, sizeof m2, mp_rms(&st->qc.mp, sys, 1));
		fprintf(out, "  %-6s %5u %7llu %6u %5u %s %s ", si->name, sl[sys].sats,
			(unsigned long long)sl[sys].obs, st->qc.slips[sys], sl[sys].intr, m1, m2);
		for (k = 0; k < si->nsig && k < 8; k++)
			if (sl[sys].nsig_seen[k])
				fprintf(out, " %s %.1f", si->sig[k].name, sl[sys].cn0[k].mean);
		fputc('\n', out);
	}
}

static void list_interruptions(FILE *out, const struct station *st, int max_list)
{
	const struct vec *iv = &st->qc.intr;
	size_t i;

	if (iv->n == 0) {
		fprintf(out, "  Interruptions none\n");
		return;
	}
	fprintf(out, "  Interruptions %zu\n", iv->n);
	for (i = 0; i < iv->n && (max_list <= 0 || i < (size_t)max_list); i++) {
		const struct interruption *in = vec_at(iv, i);
		char what[24], t[16];

		put_sat(what, sizeof what, in->sys, in->prn, in->sig);
		fmt_hms(t, sizeof t, qc_epoch_time(&st->qc, in->ep));
		fprintf(out, "    %-8s %s  %3u epoch%s  ", what, t, in->nep,
			in->nep == 1 ? " " : "s");
		if (in->lost)
			fprintf(out, "lock lost, %u s after reacquisition\n", in->lock_after);
		else
			fprintf(out, "lock kept, %u s\n", in->lock_after);
	}
	if (i < iv->n)
		fprintf(out, "    ... %zu more\n", iv->n - i);
}

static void table_signals(FILE *out, const struct station *st)
{
	struct sigstat **v;
	size_t n, i;

	n = st_sorted(&st->qc.sigs, &v);
	fprintf(out, "  Signal        Obs    PR    CP   C/N0  Slips  Intr  Passes  First     Last\n");
	for (i = 0; i < n; i++) {
		const struct sigstat *s = v[i];
		char what[24], t0[16], t1[16];

		const char *orbit = "";

		put_sat(what, sizeof what, s->sys, s->prn, s->sig);
		fmt_hms(t0, sizeof t0, qc_epoch_time(&st->qc, s->first_ep));
		fmt_hms(t1, sizeof t1, qc_epoch_time(&st->qc, s->last_ep));
		if (s->sys == XRB_SYS_BDS && bds_orbit(s->prn) == ORBIT_GEO)
			orbit = "  GEO";
		else if (s->sys == XRB_SYS_BDS && bds_orbit(s->prn) == ORBIT_IGSO)
			orbit = "  IGSO";
		fprintf(out, "    %-8s %5u %5u %5u %6.1f %6u %5u %7u  %s  %s%s\n", what, s->nobs,
			s->npr, s->ncp, s->cn0.mean, s->slips, s->intr, s->passes, t0, t1, orbit);
	}
	free(v);
}

void report_station(FILE *out, const struct station *st, const struct report_opts *o)
{
	fprintf(out, "Station %s", st->code);
	if (st->have_info && st->info.number[0])
		fprintf(out, "  %s", st->info.number);
	fputc('\n', out);
	if (st->have_info)
		line_receiver(out, st);
	if (!st->have_qc) {
		fprintf(out, "  no observations\n\n");
		return;
	}
	line_log(out, st);
	line_session(out, st);
	line_epochs(out, st);
	line_position(out, st);
	line_health(out, st);
	table_systems(out, st);
	list_interruptions(out, st, o->max_list);
	if (o->signals)
		table_signals(out, st);
	fputc('\n', out);
}

static const char *check_word(const struct station *st)
{
	if (!st->have_qc)
		return "no data";
	if (!st->chk.done)
		return "no summary";
	return st->chk.ok ? "ok" : "FAILED";
}

void report_network(FILE *out, struct station *const *st, size_t n,
		    const struct report_opts *o)
{
	size_t i;

	(void)o;
	fprintf(out, "Network summary, %zu station%s\n", n, n == 1 ? "" : "s");
	fprintf(out, "  Station  Receiver      Epochs  Compl.      Obs  Slips  Intr  MP1 GPS  Check\n");
	for (i = 0; i < n; i++) {
		const struct station *s = st[i];
		char pc[16], m1[16];
		u32 slips = 0, intr;
		int k;

		if (!s->have_qc) {
			fprintf(out, "  %-7s  %-12s  %s\n", s->code,
				s->have_info ? s->info.receiver : "?", check_word(s));
			continue;
		}
		for (k = 0; k < XRB_NSYS; k++)
			slips += s->qc.slips[k];
		intr = (u32)s->qc.intr.n;
		fmt_mp(m1, sizeof m1, mp_rms(&s->qc.mp, XRB_SYS_GPS, 0));
		fprintf(out, "  %-7s  %-12s  %6u  %6s  %7llu  %5u  %4u  %7s  %s\n", s->code,
			s->have_info ? s->info.receiver : "?", s->qc.nepochs,
			percent(pc, sizeof pc, s->qc.nepochs, station_expected_epochs(s)),
			(unsigned long long)s->qc.nobs, slips, intr, m1, check_word(s));
	}
	fputc('\n', out);
}

void report_checks(FILE *out, struct station *const *st, size_t n,
		   const struct report_opts *o)
{
	size_t i, j;

	fprintf(out, "Self-check against the receiver summaries\n");
	for (i = 0; i < n; i++) {
		const struct station *s = st[i];
		const struct check_result *c = &s->chk;

		if (!c->done) {
			fprintf(out, "  %-6s %s\n", s->code, check_word(s));
			continue;
		}
		if (c->ok) {
			fprintf(out, "  %-6s ok (%u epochs, %llu observations, %u signals)\n",
				s->code, c->epochs_ours, (unsigned long long)c->obs_ours,
				c->compared);
			continue;
		}
		fprintf(out, "  %-6s FAILED\n", s->code);
		if (c->epochs_ours != c->epochs_theirs)
			fprintf(out, "         epochs: log %u, receiver %u\n", c->epochs_ours,
				c->epochs_theirs);
		if (c->obs_ours != c->obs_theirs)
			fprintf(out, "         observations: log %llu, receiver %llu\n",
				(unsigned long long)c->obs_ours,
				(unsigned long long)c->obs_theirs);
		if (c->mism.n)
			fprintf(out, "         %zu of %u signals differ\n", c->mism.n, c->compared);
		for (j = 0; j < c->mism.n && (o->max_list <= 0 || j < (size_t)o->max_list); j++) {
			const struct mismatch *m = vec_at(&c->mism, j);
			char what[24];

			put_sat(what, sizeof what, m->sys, m->prn, m->sig);
			fprintf(out, "         %-8s log %u, receiver %u\n", what, m->ours, m->theirs);
		}
		if (j < c->mism.n)
			fprintf(out, "         ... %zu more\n", c->mism.n - j);
	}
}

void report_findings(FILE *out, const struct conf *c, const struct vec *findings)
{
	size_t i;

	fprintf(out, "\nFindings for %s (limits from %s)\n", c->name, c->path);
	if (findings->n == 0)
		fprintf(out, "  none\n");
	for (i = 0; i < findings->n; i++) {
		const struct finding *f = vec_at(findings, i);

		fprintf(out, "  %-6s %s\n", f->code, f->text);
	}
}

void report_logstats(FILE *out, const struct station *st)
{
	const struct xrb_blkstats *b = &st->bst;
	const struct xrb_rdstats *r = &st->rst;
	const char *order = st->order_pages[1] == 0 ? "little-endian" :
			    st->order_pages[0] == 0 ? "big-endian" : "mixed byte order";

	fprintf(out, "%s: %s\n", st->code, st->path);
	fprintf(out, "  pages    %llu of %u bytes, records %s; %llu rejected (magic %llu, header %llu, checksum %llu, payload %llu)\n",
		(unsigned long long)b->blocks, st->blk_size, order,
		(unsigned long long)b->rejected, (unsigned long long)b->bad_magic,
		(unsigned long long)b->bad_header, (unsigned long long)b->bad_crc,
		(unsigned long long)b->bad_payload);
	fprintf(out, "           page number gaps %llu (%llu pages), %llu trailing bytes, payload %llu bytes stored, %llu decoded\n",
		(unsigned long long)b->seq_gaps, (unsigned long long)b->seq_missing,
		(unsigned long long)b->tail_bytes, (unsigned long long)b->stored,
		(unsigned long long)b->decoded);
	fprintf(out, "  records  %llu; split %llu (%llu after rejected pages), incomplete %llu; stray parts %llu, bad parts %llu, bad headers %llu, unknown %llu\n",
		(unsigned long long)r->records, (unsigned long long)r->split,
		(unsigned long long)r->resumed, (unsigned long long)r->partial,
		(unsigned long long)r->orphan_parts, (unsigned long long)r->bad_parts,
		(unsigned long long)r->bad_records, (unsigned long long)r->unknown);
	fprintf(out, "  decoded  %u epochs, %u fixes, %u status, %u events, %u summaries; %u undecodable, %u of wrong length\n",
		st->n_epoch, st->n_pvt, st->n_status, st->n_event, st->n_summary,
		st->undecodable, st->bad_length);
}
