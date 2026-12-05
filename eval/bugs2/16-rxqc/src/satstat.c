/*
 * satstat.c - per satellite and signal tracking statistics.
 *
 * An open-addressing hash table keyed by (system, PRN, signal).  Epoch
 * records list the signals of one satellite next to each other, and the
 * QC code asks for the same entry several times per observation, so the
 * last entry found is remembered.
 */
#include <stdlib.h>
#include <string.h>

#include "satstat.h"

static u32 key_of(int sys, int prn, int sig)
{
	return (u32)sys << 16 | (u32)prn << 8 | (u32)sig;
}

static u32 hash_key(u32 k)
{
	k ^= k >> 15;
	k *= 0x2c1b3c6du;
	k ^= k >> 12;
	k *= 0x297a2d39u;
	k ^= k >> 15;
	return k;
}

static int matches(const struct sigstat *s, u32 key)
{
	return s->used && key_of(s->sys, s->prn, s->sig) == key;
}

void st_init(struct sigtable *t)
{
	t->cap = 64;
	t->n = 0;
	t->slot = xcalloc(t->cap, sizeof *t->slot);
	t->last = NULL;
}

void st_free(struct sigtable *t)
{
	free(t->slot);
	t->slot = NULL;
	t->cap = t->n = 0;
	t->last = NULL;
}

static struct sigstat *probe(const struct sigtable *t, u32 key)
{
	u32 i = hash_key(key) & (t->cap - 1);

	while (t->slot[i].used && !matches(&t->slot[i], key))
		i = (i + 1) & (t->cap - 1);
	return &t->slot[i];
}

static void rehash(struct sigtable *t)
{
	struct sigstat *old = t->slot;
	u32 oldcap = t->cap, i;

	t->cap *= 2;
	t->slot = xcalloc(t->cap, sizeof *t->slot);
	for (i = 0; i < oldcap; i++) {
		if (old[i].used) {
			struct sigstat *s = probe(t, key_of(old[i].sys, old[i].prn, old[i].sig));

			*s = old[i];
		}
	}
	free(old);
	t->last = NULL;
}

struct sigstat *st_find(struct sigtable *t, int sys, int prn, int sig)
{
	u32 key = key_of(sys, prn, sig);
	struct sigstat *s;

	if (t->last && matches(t->last, key))
		return t->last;
	s = probe(t, key);
	if (!s->used)
		return NULL;
	t->last = s;
	return s;
}

struct sigstat *st_get(struct sigtable *t, int sys, int prn, int sig)
{
	u32 key = key_of(sys, prn, sig);
	struct sigstat *s;

	if (t->last && matches(t->last, key))
		return t->last;
	if (2 * (t->n + 1) > t->cap)
		rehash(t);
	s = probe(t, key);
	if (!s->used) {
		memset(s, 0, sizeof *s);
		s->used = 1;
		s->sys = (u8)sys;
		s->prn = (u8)prn;
		s->sig = (u8)sig;
		rs_init(&s->cn0);
		t->n++;
	}
	t->last = s;
	return s;
}

static int cmp_sig(const void *a, const void *b)
{
	const struct sigstat *x = *(const struct sigstat *const *)a;
	const struct sigstat *y = *(const struct sigstat *const *)b;
	u32 kx = key_of(x->sys, x->prn, x->sig), ky = key_of(y->sys, y->prn, y->sig);

	return kx < ky ? -1 : kx > ky;
}

/* All entries ordered by system, PRN and signal.  Free *out with free(). */
size_t st_sorted(const struct sigtable *t, struct sigstat ***out)
{
	struct sigstat **v = xmalloc((t->n ? t->n : 1) * sizeof *v);
	size_t n = 0;
	u32 i;

	for (i = 0; i < t->cap; i++)
		if (t->slot[i].used)
			v[n++] = &t->slot[i];
	qsort(v, n, sizeof *v, cmp_sig);
	*out = v;
	return n;
}
