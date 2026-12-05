/*
 * limits.c - findings: stations outside the network's QC limits or with
 * equipment other than configured.
 */
#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "gnss.h"
#include "limits.h"

static void add(struct vec *out, const struct station *st, const char *fmt, ...)
	__attribute__((format(printf, 3, 4)));

static void add(struct vec *out, const struct station *st, const char *fmt, ...)
{
	struct finding *f = vec_push(out);
	va_list ap;

	memcpy(f->code, st->code, sizeof f->code);
	va_start(ap, fmt);
	vsnprintf(f->text, sizeof f->text, fmt, ap);
	va_end(ap);
}

static void check_equipment(const struct conf_station *cs, const struct station *st,
			    struct vec *out)
{
	const struct station_info *si = &st->info;

	if (!st->have_info) {
		add(out, st, "no station record in the log");
		return;
	}
	if (cs->number[0] && strcmp(cs->number, si->number) != 0)
		add(out, st, "marker number %s, configured %s", si->number, cs->number);
	if (cs->receiver[0] && strcmp(cs->receiver, si->receiver) != 0)
		add(out, st, "receiver %s, configured %s", si->receiver, cs->receiver);
	if (cs->firmware[0] && strcmp(cs->firmware, si->firmware) != 0)
		add(out, st, "firmware %s, configured %s", si->firmware, cs->firmware);
	if (cs->antenna[0] && (strcmp(cs->antenna, si->antenna) != 0 ||
			       strcmp(cs->radome, si->radome[0] ? si->radome : "NONE") != 0))
		add(out, st, "antenna %s %s, configured %s %s", si->antenna,
		    si->radome[0] ? si->radome : "NONE", cs->antenna, cs->radome);
}

static void check_quality(const struct conf_limits *l, const struct station *st,
			  struct vec *out)
{
	const struct qc *q = &st->qc;
	s64 expected = station_expected_epochs(st);
	u32 slips = 0;
	int sys, k;

	if (expected > 0) {
		double pc = 100.0 * q->nepochs / (double)expected;

		if (pc < l->completeness)
			add(out, st, "completeness %.1f %% below %.1f %%", pc, l->completeness);
	}
	for (sys = 0; sys < XRB_NSYS; sys++) {
		for (k = 0; k < 2; k++) {
			double v = mp_rms(&q->mp, sys, k);

			if (!isnan(v) && v > l->mp)
				add(out, st, "%s MP%d %.2f m above %.2f m", sys_name(sys), k + 1, v, l->mp);
		}
		slips += q->slips[sys];
	}
	if (q->nobs > 0 && 1000.0 * slips / (double)q->nobs > l->slips)
		add(out, st, "%u slips in %llu observations, more than %.1f per 1000", slips,
		    (unsigned long long)q->nobs, l->slips);
	if (q->intr.n > l->interruptions)
		add(out, st, "%zu tracking interruptions, more than %u", q->intr.n,
		    l->interruptions);
	if (st->pvt.have_offset) {
		double h = hypot(st->pvt.offset_enu[0], st->pvt.offset_enu[1]);

		if (h > l->offset)
			add(out, st, "mean position %.2f m from the nominal one", h);
	}
	if (st->rx.ant_faults)
		add(out, st, "antenna fault reported");
	if (st->rx.restarts)
		add(out, st, "receiver restarted");
}

/* Mean C/N0 of the first signal of each system, over all satellites */
static void check_signal(const struct conf_limits *l, const struct station *st,
			 struct vec *out)
{
	struct runstat rs[XRB_NSYS];
	struct sigstat **v;
	size_t n, i;
	int sys;

	for (sys = 0; sys < XRB_NSYS; sys++)
		rs_init(&rs[sys]);
	n = st_sorted(&st->qc.sigs, &v);
	for (i = 0; i < n; i++)
		if (v[i]->sig == 0)
			rs_merge(&rs[v[i]->sys], &v[i]->cn0);
	free(v);
	for (sys = 0; sys < XRB_NSYS; sys++)
		if (rs[sys].n > 0 && rs[sys].mean < l->cn0)
			add(out, st, "%s %s mean C/N0 %.1f dB-Hz below %.1f", sys_name(sys),
			    sig_name(sys, 0), rs[sys].mean, l->cn0);
}

void limits_check(const struct conf *c, struct station *const *st, size_t n,
		  struct vec *out)
{
	size_t i;

	for (i = 0; i < n; i++) {
		const struct conf_station *cs = conf_find(c, st[i]->code);

		if (!cs)
			add(out, st[i], "station not in the network configuration");
		else
			check_equipment(cs, st[i], out);
		if (!st[i]->have_qc)
			continue;
		check_quality(&c->lim, st[i], out);
		check_signal(&c->lim, st[i], out);
	}
	for (i = 0; i < c->nst; i++) {
		size_t j;
		int found = 0;

		for (j = 0; j < n && !found; j++)
			found = strcmp(c->st[i].code, st[j]->code) == 0;
		if (!found) {
			struct finding *f = vec_push(out);

			memcpy(f->code, c->st[i].code, sizeof f->code);
			snprintf(f->text, sizeof f->text, "no log");
		}
	}
}
