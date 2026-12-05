/*
 * check.c - comparison with the receiver's own session summary.
 *
 * At the end of a session the receiver writes how many epochs and how
 * many observations of every satellite and signal it logged.  The counts
 * found in the log must agree with it; a difference means that the log
 * was damaged or that it was not read correctly.
 */
#include <stdlib.h>
#include <string.h>

#include "check.h"

void check_init(struct check_result *c)
{
	memset(c, 0, sizeof *c);
	vec_init(&c->mism, sizeof(struct mismatch));
}

void check_free(struct check_result *c)
{
	vec_free(&c->mism);
}

static void add_mismatch(struct check_result *c, int sys, int prn, int sig,
			 u32 ours, u32 theirs)
{
	struct mismatch *m = vec_push(&c->mism);

	m->sys = (u8)sys;
	m->prn = (u8)prn;
	m->sig = (u8)sig;
	m->ours = ours;
	m->theirs = theirs;
}

static int cmp_mismatch(const void *a, const void *b)
{
	const struct mismatch *x = a, *y = b;

	if (x->sys != y->sys)
		return x->sys - y->sys;
	if (x->prn != y->prn)
		return x->prn - y->prn;
	return x->sig - y->sig;
}

void check_station(struct check_result *c, struct qc *q, const struct rx_summary *sum)
{
	struct sigstat **v;
	size_t n, i;

	c->done = 1;
	c->epochs_ours = q->nepochs;
	c->epochs_theirs = sum->nepochs;
	c->obs_ours = q->nobs;
	c->obs_theirs = sum->nobs;

	for (i = 0; i < sum->ent.n; i++) {
		const struct sum_entry *e = vec_at(&sum->ent, i);
		const struct sigstat *s = st_find(&q->sigs, e->sys, e->prn, e->sig);
		u32 ours = s ? s->nobs : 0;

		c->compared++;
		if (ours != e->nobs)
			add_mismatch(c, e->sys, e->prn, e->sig, ours, e->nobs);
	}

	/* signals we saw that the receiver does not list */
	if (!sum->partial) {
		n = st_sorted(&q->sigs, &v);
		for (i = 0; i < n; i++) {
			size_t j;
			int listed = 0;

			for (j = 0; j < sum->ent.n && !listed; j++) {
				const struct sum_entry *e = vec_at(&sum->ent, j);

				listed = e->sys == v[i]->sys && e->prn == v[i]->prn &&
					 e->sig == v[i]->sig;
			}
			if (!listed)
				add_mismatch(c, v[i]->sys, v[i]->prn, v[i]->sig, v[i]->nobs, 0);
		}
		free(v);
	}

	if (c->mism.n > 1)
		qsort(c->mism.v, c->mism.n, c->mism.size, cmp_mismatch);
	c->ok = c->mism.n == 0 && c->epochs_ours == c->epochs_theirs &&
		c->obs_ours == c->obs_theirs;
}
