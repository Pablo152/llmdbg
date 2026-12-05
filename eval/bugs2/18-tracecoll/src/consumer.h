/* consumer.h - the collector thread: drains every source's ring */
#ifndef CONSUMER_H
#define CONSUMER_H

#include <stdint.h>

#include "bell.h"
#include "decode.h"
#include "producer.h"

struct consumer {
	struct source *src;
	unsigned nsrc;
	struct decoder *dec;		/* one per source */
	struct bell *bell;
	unsigned budget;		/* frames taken from a ring per round */

	uint64_t rounds;
	uint64_t idle_rounds;
	uint64_t sleeps;
};

void consumer_init(struct consumer *c, struct source *src, unsigned nsrc,
		   struct bell *bell);
void consumer_free(struct consumer *c);

/* Thread body; arg is the struct consumer. */
void *consumer_main(void *arg);

#endif
