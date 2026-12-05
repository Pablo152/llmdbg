/* consumer.c - the collector thread: drains every source's ring
 *
 * The rings are visited round robin, up to `budget` frames from each per
 * round, so that a busy source cannot starve the others.  When a whole
 * round finds nothing the thread spins for a while and then sleeps on the
 * bell until some source publishes.
 */
#include "consumer.h"

#include <stdlib.h>

#include "util.h"

#define CONSUMER_BUDGET	256
#define IDLE_SPINS	64

void consumer_init(struct consumer *c, struct source *src, unsigned nsrc,
		   struct bell *bell)
{
	unsigned i;

	c->src = src;
	c->nsrc = nsrc;
	c->bell = bell;
	c->budget = CONSUMER_BUDGET;
	c->rounds = 0;
	c->idle_rounds = 0;
	c->sleeps = 0;
	c->dec = xcalloc(nsrc, sizeof(*c->dec));
	for (i = 0; i < nsrc; i++)
		decoder_init(&c->dec[i], &src[i]);
}

void consumer_free(struct consumer *c)
{
	unsigned i;

	for (i = 0; i < c->nsrc; i++)
		decoder_free(&c->dec[i]);
	free(c->dec);
	c->dec = NULL;
}

/* Take up to budget frames from source i; returns how many. */
static unsigned drain(struct consumer *c, unsigned i)
{
	struct ring *r = &c->src[i].ring;
	struct decoder *d = &c->dec[i];
	unsigned n = 0;

	while (n < c->budget) {
		const struct ring_rec *rec = ring_peek(r);
		int end;

		if (rec == NULL) {
			/* Let a waiting writer have the space back. */
			ring_release(r);
			break;
		}
		end = decoder_feed(d, rec);
		ring_consume(r, rec);
		n++;
		if (end) {
			ring_release(r);
			break;
		}
	}
	return n;
}

static int any_readable(void *arg)
{
	struct consumer *c = arg;
	unsigned i;

	for (i = 0; i < c->nsrc; i++)
		if (!c->dec[i].eos_seen && ring_readable(&c->src[i].ring))
			return 1;
	return 0;
}

void *consumer_main(void *arg)
{
	struct consumer *c = arg;
	unsigned open = c->nsrc;
	unsigned idle = 0;

	while (open > 0) {
		unsigned got = 0, i;

		for (i = 0; i < c->nsrc; i++) {
			struct decoder *d = &c->dec[i];

			if (d->eos_seen)
				continue;
			got += drain(c, i);
			if (d->eos_seen)
				open--;
		}
		c->rounds++;
		if (got > 0) {
			idle = 0;
			continue;
		}
		c->idle_rounds++;
		if (++idle < IDLE_SPINS) {
			cpu_relax();
			continue;
		}
		c->sleeps++;
		bell_wait(c->bell, any_readable, c);
		idle = 0;
	}

	/* Nothing may follow the end of a stream. */
	for (unsigned i = 0; i < c->nsrc; i++)
		if (ring_peek(&c->src[i].ring) != NULL)
			die("%s: data after the end of the stream", c->src[i].name);
	return NULL;
}
