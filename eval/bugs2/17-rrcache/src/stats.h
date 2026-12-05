/* Run counters. */
#ifndef RRC_STATS_H
#define RRC_STATS_H

#include <stddef.h>
#include <stdint.h>

#include "rrtype.h"

#define TTL_BUCKETS 7

struct type_stats {
	unsigned long queries;
	unsigned long hits;
	unsigned long neg_hits;
	unsigned long misses;
	unsigned long stored;
};

struct cache_stats {
	unsigned long queries, hits, cname_hits, neg_hits, misses;
	unsigned long chain_too_long;
	unsigned long addl_wanted, addl_found;

	unsigned long answers, stored, replaced, refused, conflicts;
	unsigned long ttl0, capped, rejected;
	unsigned long negatives, neg_stored, neg_replaced;

	unsigned long expired, neg_expired;
	unsigned long evicted, evicted_bytes;
	unsigned long flushed, neg_flushed;
	unsigned long flush_ops;

	unsigned long rank_stored[5];
	unsigned long ttl_hist[TTL_BUCKETS];
	struct type_stats type[TS_NSLOTS];
	size_t peak_used;
};

void stats_count_ttl(struct cache_stats *st, uint32_t ttl);
const char *stats_ttl_label(unsigned bucket);

#endif
