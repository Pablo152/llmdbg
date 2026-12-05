/* Feeding captured messages to the cache. */
#ifndef RRC_INGEST_H
#define RRC_INGEST_H

#include <stddef.h>
#include <stdint.h>

#include "cache.h"

#define VERIFY_LIST 5

struct verify {
	unsigned long checked;       /* answers served from the cache and compared */
	unsigned long differ;
	unsigned nlisted;
	char listed[VERIFY_LIST][320];
};

struct ingest_stats {
	unsigned long clients, upstream, commands;
	unsigned long sets, records, ignored;
	unsigned long negatives;
};

/* An upstream response: cache its RRsets (by section and rank) and the
 * negative answer it implies, if any.  -1 if the message is malformed. */
int ingest_upstream(struct cache *c, struct ingest_stats *is, const uint8_t *msg, size_t len,
		    char *err, size_t errlen);

/* A client transaction: answer the query from the cache and, if the cache
 * had the answer, compare it with what the resolver sent. */
int ingest_client(struct cache *c, struct ingest_stats *is, struct verify *v, uint64_t ms,
		  const uint8_t *query, size_t qlen, const uint8_t *resp, size_t rlen,
		  char *err, size_t errlen);

/* An operator command. */
int ingest_command(struct cache *c, struct ingest_stats *is, const uint8_t *text, size_t len,
		   char *err, size_t errlen);

#endif
