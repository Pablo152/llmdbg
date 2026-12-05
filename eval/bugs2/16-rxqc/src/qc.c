/*
 * qc.c - observation quality checks of one station.
 *
 * Epochs are numbered on the logging interval grid from the session start.
 * For every satellite and signal the epochs with an observation are
 * tracked; a gap of up to max_gap epochs between two observations is a
 * tracking interruption, a longer one separates two passes (the satellite
 * set and rose again, or was masked for long).  Epochs that the receiver
 * did not log at all (restart, power failure) do not make an interruption.
 */
#include <stdlib.h>
#include <string.h>

#include "gtime.h"
#include "qc.h"
#include "util.h"

/* MP arcs shorter than this many epochs are not used */
#define MP_MIN_ARC 10

void qc_init(struct qc *q, s64 t0, u32 interval_ms, u32 max_gap_s)
{
	memset(q, 0, sizeof *q);
	q->t0 = t0;
	q->interval_ms = interval_ms;
	q->max_gap = max_gap_s * 1000 / interval_ms;
	if (q->max_gap < 1)
		q->max_gap = 1;
	q->nsat_min = ~0u;
	rs_init(&q->obs_per_epoch);
	st_init(&q->sigs);
	vec_init(&q->intr, sizeof(struct interruption));
	mp_init(&q->mp, MP_MIN_ARC);
}

void qc_free(struct qc *q)
{
	st_free(&q->sigs);
	vec_free(&q->intr);
	free(q->have);
	q->have = NULL;
	q->have_cap = 0;
}

static void mark_epoch(struct qc *q, u32 ep)
{
	if (ep >= q->have_cap) {
		u32 cap = q->have_cap ? q->have_cap : 1024;

		while (cap <= ep)
			cap *= 2;
		q->have = xrealloc(q->have, cap / 8);
		memset(q->have + q->have_cap / 8, 0, (cap - q->have_cap) / 8);
		q->have_cap = cap;
	}
	q->have[ep / 8] |= (u8)(1u << (ep % 8));
}

static int epoch_logged(const struct qc *q, u32 ep)
{
	return ep < q->have_cap && (q->have[ep / 8] >> (ep % 8) & 1);
}

/* Logged epochs in [from, to) */
static u32 logged_between(const struct qc *q, u32 from, u32 to)
{
	u32 n = 0;

	for (; from < to; from++)
		n += (u32)epoch_logged(q, from);
	return n;
}

s64 qc_epoch_time(const struct qc *q, u32 ep)
{
	return q->t0 + (s64)ep * q->interval_ms;
}

static void add_interruption(struct qc *q, const struct sigstat *s,
			     const struct obs *o, u32 nep, int lost)
{
	struct interruption *in = vec_push(&q->intr);
	u32 ep = s->last_ep + 1;

	while (!epoch_logged(q, ep))
		ep++;
	in->sys = o->sys;
	in->prn = o->prn;
	in->sig = o->sig;
	in->ep = ep;
	in->nep = nep;
	in->lock_after = o->lock;
	in->lost = lost;
}

static void track(struct qc *q, u32 ep, const struct obs *o)
{
	struct sigstat *s = st_get(&q->sigs, o->sys, o->prn, o->sig);

	if (s->nobs == 0) {
		s->first_ep = ep;
		s->passes = 1;
	} else {
		u32 gap = ep - s->last_ep - 1;
		u32 elapsed = (ep - s->last_ep) * q->interval_ms / 1000;
		int lost = (o->flags & XRB_OF_LLI) || o->lock < elapsed;

		if (gap > q->max_gap) {
			s->passes++;
		} else {
			u32 nep = gap ? logged_between(q, s->last_ep + 1, ep) : 0;

			if (nep > 0) {
				s->intr++;
				add_interruption(q, s, o, nep, lost);
			}
			if (lost) {
				s->slips++;
				q->slips[o->sys]++;
			}
		}
	}
	s->nobs++;
	if (o->flags & XRB_OF_PR)
		s->npr++;
	if (o->flags & XRB_OF_CP)
		s->ncp++;
	rs_add(&s->cn0, o->cn0);
	s->last_ep = ep;
	s->last_lock = o->lock;
}

void qc_epoch(struct qc *q, const struct epoch *e)
{
	s64 dt = e->t - q->t0;
	u32 ep, i;

	if (dt < 0) {
		q->repeated++;
		return;
	}
	if (dt % q->interval_ms != 0)
		q->off_grid++;
	ep = (u32)((dt + q->interval_ms / 2) / q->interval_ms);
	if (q->nepochs > 0) {
		if (ep <= q->last_ep) {
			q->repeated++;
			return;
		}
		q->missing += ep - q->last_ep - 1;
	}
	q->nepochs++;
	q->last_ep = ep;
	mark_epoch(q, ep);
	if (e->partial)
		q->partial++;
	if (e->flags & XRB_EF_POWER_FAIL)
		q->power_fail++;
	q->dropped_obs += e->dropped;
	q->nobs += e->nobs;
	rs_add(&q->obs_per_epoch, e->nobs);
	if (e->nsat < q->nsat_min)
		q->nsat_min = e->nsat;
	if (e->nsat > q->nsat_max)
		q->nsat_max = e->nsat;

	for (i = 0; i < e->nobs; i++)
		track(q, ep, &e->obs[i]);
	mp_epoch(&q->mp, ep, e);
}

static int cmp_intr(const void *a, const void *b)
{
	const struct interruption *x = a, *y = b;

	if (x->ep != y->ep)
		return x->ep < y->ep ? -1 : 1;
	if (x->sys != y->sys)
		return x->sys - y->sys;
	if (x->prn != y->prn)
		return x->prn - y->prn;
	return x->sig - y->sig;
}

void qc_finish(struct qc *q)
{
	mp_finish(&q->mp);
	if (q->intr.n > 1)
		qsort(q->intr.v, q->intr.n, q->intr.size, cmp_intr);
	if (q->nepochs == 0)
		q->nsat_min = 0;
}
