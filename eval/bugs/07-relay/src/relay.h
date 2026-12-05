#ifndef RELAY_RELAY_H
#define RELAY_RELAY_H

#include <pthread.h>
#include <stddef.h>
#include <stdint.h>

#include "cache.h"
#include "metrics.h"
#include "tier2.h"
#include "trace.h"
#include "upstream.h"

#define MAX_OBJECT (64 * 1024)

struct relay_config {
	unsigned workers;
	size_t cache_entries;
	int64_t upstream_us;
	int64_t tier2_write_us;
	int64_t tier2_read_us;
	int64_t report_ms;
	const char *trace_file;
};

struct relay {
	struct relay_config cfg;
	struct trace trace;
	struct cache *cache;
	struct tier2 *t2;
	struct upstream *up;
	struct metrics *m;

	/* metric ids */
	int m_requests;
	int m_hits;
	int m_tier2_hits;
	int m_misses;
	int m_evictions;
	int m_demoted_bytes;
	int m_upstream_bytes;
	int m_latency;

	pthread_mutex_t cursor_lock;
	size_t cursor;
};

int relay_init(struct relay *r, const struct relay_config *cfg);
void relay_destroy(struct relay *r);

/* Serves the whole trace with cfg.workers threads; returns when done. */
int relay_run(struct relay *r);

#endif
