/*
 * mp.c - code multipath from dual-frequency code and phase.
 *
 * For a signal pair a, b with alpha = (fa / fb)^2 and phases La, Lb in
 * metres:
 *
 *   MPa = Pa - (1 + 2 / (alpha - 1)) La + (2 / (alpha - 1)) Lb
 *   MPb = Pb - (2 alpha / (alpha - 1)) La + (2 alpha / (alpha - 1) - 1) Lb
 *
 * Both contain the code multipath and noise plus a constant per tracking
 * arc (ambiguities, hardware delays), so the RMS is taken about the mean of
 * each arc.  An arc ends at a missing epoch, a slip on either signal or a
 * jump of the combination; arcs shorter than min_arc are not used.
 */
#include <math.h>
#include <string.h>

#include "mp.h"

void mp_init(struct mp_state *m, u32 min_arc)
{
	memset(m, 0, sizeof *m);
	m->min_arc = min_arc;
	m->jump = 5.0;
}

static void arc_close(struct mp_state *m, int idx)
{
	struct mp_arc *a = &m->arc[idx];
	struct mp_sys *s = &m->sys[sat_sys(idx)];

	if (!a->active)
		return;
	if (a->n >= m->min_arc) {
		s->ss_a += a->sumsq_a - a->sum_a * a->sum_a / a->n;
		s->ss_b += a->sumsq_b - a->sum_b * a->sum_b / a->n;
		s->dof += a->n - 1;
		s->arcs++;
	} else {
		s->short_arcs++;
	}
	a->active = 0;
}

static void arc_add(struct mp_arc *a, u32 ep, double va, double vb,
		    u32 lock_a, u32 lock_b)
{
	if (!a->active) {
		memset(a, 0, sizeof *a);
		a->active = 1;
		a->ref_a = va;
		a->ref_b = vb;
	}
	va -= a->ref_a;
	vb -= a->ref_b;
	a->sum_a += va;
	a->sumsq_a += va * va;
	a->sum_b += vb;
	a->sumsq_b += vb * vb;
	a->n++;
	a->last_ep = ep;
	a->lock_a = lock_a;
	a->lock_b = lock_b;
}

static int slipped(const struct obs *o, u32 prev_lock)
{
	return (o->flags & (XRB_OF_LLI | XRB_OF_HALF)) || o->lock < prev_lock;
}

static void sat_epoch(struct mp_state *m, u32 ep, const struct obs *oa,
		      const struct obs *ob)
{
	int idx = sat_index(oa->sys, oa->prn);
	struct mp_arc *a = &m->arc[idx];
	double fa = sig_freq(oa->sys, oa->sig, oa->prn);
	double fb = sig_freq(ob->sys, ob->sig, ob->prn);
	double alpha, la, lb, va, vb;

	if (fa <= 0.0 || fb <= 0.0 || fa == fb)
		return;
	alpha = (fa / fb) * (fa / fb);
	la = oa->cp * CLIGHT / fa;
	lb = ob->cp * CLIGHT / fb;
	va = oa->pr - (1.0 + 2.0 / (alpha - 1.0)) * la + 2.0 / (alpha - 1.0) * lb;
	vb = ob->pr - 2.0 * alpha / (alpha - 1.0) * la +
	     (2.0 * alpha / (alpha - 1.0) - 1.0) * lb;

	if (a->active) {
		int brk = ep != a->last_ep + 1 || slipped(oa, a->lock_a) ||
			  slipped(ob, a->lock_b);

		if (!brk && a->n > 0) {
			double ma = a->ref_a + a->sum_a / a->n;
			double mb = a->ref_b + a->sum_b / a->n;

			if (fabs(va - ma) > m->jump || fabs(vb - mb) > m->jump) {
				m->sys[sat_sys(idx)].jumps++;
				brk = 1;
			}
		}
		if (brk)
			arc_close(m, idx);
	}
	arc_add(a, ep, va, vb, oa->lock, ob->lock);
}

void mp_epoch(struct mp_state *m, u32 ep, const struct epoch *e)
{
	const struct obs *first[NSAT_ALL];
	const struct obs *second[NSAT_ALL];
	u8 present[NSAT_ALL];
	u32 i;

	memset(present, 0, sizeof present);
	for (i = 0; i < e->nobs; i++) {
		const struct obs *o = &e->obs[i];
		const struct sys_info *si = sys_get(o->sys);
		int idx = sat_index(o->sys, o->prn);

		if ((o->flags & (XRB_OF_PR | XRB_OF_CP)) != (XRB_OF_PR | XRB_OF_CP))
			continue;
		if (o->sig == si->mp_a) {
			first[idx] = o;
			present[idx] |= 1;
		} else if (o->sig == si->mp_b) {
			second[idx] = o;
			present[idx] |= 2;
		}
	}
	for (i = 0; i < NSAT_ALL; i++)
		if (present[i] == 3)
			sat_epoch(m, ep, first[i], second[i]);
}

void mp_finish(struct mp_state *m)
{
	int i;

	for (i = 0; i < NSAT_ALL; i++)
		arc_close(m, i);
}

double mp_rms(const struct mp_state *m, int sys, int which)
{
	const struct mp_sys *s = &m->sys[sys];

	if (s->dof == 0)
		return NAN;
	return sqrt((which ? s->ss_b : s->ss_a) / (double)s->dof);
}
