/* gen.c - deterministic event generator for one source
 *
 * A source emits bursts: a channel is drawn by weight, then a run of
 * events on that channel whose length is roughly geometric around the
 * channel's burst mean.  Events in a burst are a few microseconds apart,
 * bursts a few milliseconds.  Everything comes from one PCG32 stream, so a
 * seed always gives the same events.
 */
#include "gen.h"

#include <stdlib.h>
#include <string.h>

#include "msgfmt.h"
#include "util.h"

void gen_init(struct gen *g, const struct profile *p, uint64_t seed, unsigned stream)
{
	uint32_t *w;
	unsigned i;

	memset(g, 0, sizeof(*g));
	rng_seed(&g->rng, seed, stream);
	g->prof = p;
	g->ch = xcalloc(p->nchan, sizeof(*g->ch));
	w = xcalloc(p->nchan, sizeof(*w));
	for (i = 0; i < p->nchan; i++) {
		const struct chan_def *d = &p->chans[i];
		struct gen_chan *c = &g->ch[i];

		c->def = d;
		w[i] = d->weight;
		if (d->vmodel == VM_GAUGE)
			c->gauge = d->a + (d->b - d->a) / 2;
		if (d->vmodel == VM_CODE) {
			const struct code_set *cs = &code_sets[d->a];
			uint32_t cw[64];
			unsigned k;

			if (cs->n > ARRAY_LEN(cw))
				die("gen: code set %s too large", cs->name);
			for (k = 0; k < cs->n; k++)
				cw[k] = cs->weights[k];
			alias_build(&c->codes, cw, cs->n);
		}
		c->phase = rng_below(&g->rng, 512);
	}
	alias_build(&g->pick, w, p->nchan);
	free(w);
	g->dump_group = msg_group("dump");
}

void gen_free(struct gen *g)
{
	unsigned i;

	for (i = 0; i < g->prof->nchan; i++)
		if (g->ch[i].def->vmodel == VM_CODE)
			alias_free(&g->ch[i].codes);
	alias_free(&g->pick);
	free(g->ch);
	g->ch = NULL;
}

static int32_t log_uniform(struct rng *r, int32_t lo, int32_t hi)
{
	unsigned elo = msb32((uint32_t)(lo > 0 ? lo : 1));
	unsigned ehi = msb32((uint32_t)hi);
	unsigned e = elo + rng_below(r, ehi - elo + 1);
	int64_t v = ((int64_t)1 << e) + rng_below(r, 1u << e);

	if (v < lo)
		v = lo;
	if (v > hi)
		v = hi;
	return (int32_t)v;
}

static int32_t next_value(struct gen *g, struct gen_chan *c)
{
	const struct chan_def *d = c->def;
	struct rng *r = &g->rng;
	int64_t v;

	switch (d->vmodel) {
	case VM_LATENCY:
		v = d->a + rng_below(r, (uint32_t)d->b) / 2 +
		    rng_below(r, (uint32_t)d->b) / 2;
		if (d->c > 0 && rng_chance(r, (unsigned)d->c))
			v += d->b + rng_below(r, (uint32_t)d->b * 8);
		return (int32_t)v;
	case VM_GAUGE:
		v = (int64_t)c->gauge + rng_range(r, -d->c, d->c);
		if (v < d->a)
			v = d->a;
		if (v > d->b)
			v = d->b;
		c->gauge = (int32_t)v;
		return c->gauge;
	case VM_COUNT:
		return 1 + (int32_t)rng_below(r, (uint32_t)d->a);
	case VM_SIZE:
		return log_uniform(r, d->a, d->b);
	case VM_RATIO:
		return rng_range(r, d->a, d->b);
	case VM_CODE:
		return code_sets[d->a].codes[alias_pick(&c->codes, r)];
	default:
		die("gen: unknown value model %u", d->vmodel);
	}
}

static uint16_t put_samples(struct gen *g, struct gen_chan *c, unsigned char *out)
{
	unsigned n = 1 + rng_below(&g->rng, c->def->parg);
	unsigned i;

	for (i = 0; i < n; i++) {
		uint32_t tri, s;

		c->phase = (c->phase + 37) & 511;
		tri = c->phase < 256 ? c->phase : 511 - c->phase;
		s = 1000 + tri * 4 + rng_below(&g->rng, 64);
		out[2 * i] = (unsigned char)(s & 0xff);
		out[2 * i + 1] = (unsigned char)(s >> 8);
	}
	return (uint16_t)(2 * n);
}

/* A dump: lines of the dump group up to a size between 1 KiB and the
 * channel's largest. */
static uint16_t put_blob(struct gen *g, struct gen_chan *c, unsigned char *out)
{
	uint32_t hi = (uint32_t)c->def->parg * 1024;
	size_t size = 1024 + 1 + rng_below(&g->rng, hi - 1024);
	size_t n = 0;

	while (n < size) {
		n += msg_pick((char *)out + n, size - n, g->dump_group, &g->rng);
		if (n < size)
			out[n++] = '\n';
	}
	return (uint16_t)n;
}

static uint16_t next_payload(struct gen *g, struct gen_chan *c, unsigned char *out)
{
	switch (c->def->pmodel) {
	case PM_NONE:
		return 0;
	case PM_TEXT:
	case PM_TAGS:
		return (uint16_t)msg_pick((char *)out, GEN_MAX_TEXT,
					  c->def->parg, &g->rng);
	case PM_SAMPLES:
		return put_samples(g, c, out);
	case PM_BLOB:
		return put_blob(g, c, out);
	default:
		die("gen: unknown payload model %u", c->def->pmodel);
	}
}

void gen_next(struct gen *g, struct event *ev)
{
	struct gen_chan *c;
	uint32_t gap;

	if (g->left == 0) {
		g->cur = alias_pick(&g->pick, &g->rng);
		g->left = rng_geom(&g->rng, g->ch[g->cur].def->burst);
		gap = 200 + rng_below(&g->rng, 5000);
		g->bursts++;
	} else {
		gap = 1 + rng_below(&g->rng, 40);
	}
	c = &g->ch[g->cur];
	g->left--;
	g->clock += gap;
	g->events++;

	ev->chan = g->cur;
	ev->tdelta = gap;
	ev->value = next_value(g, c);
	ev->plen = next_payload(g, c, ev->payload);
}
