#include "relay.h"
#include "clock.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Entries leaving the first tier go to the second. */
static void demote(void *arg, const char *key, const void *data, size_t len)
{
	struct relay *r = arg;

	tier2_put(r->t2, key, data, len);
	metrics_add(r->m, r->m_evictions, 1);
	metrics_add(r->m, r->m_demoted_bytes, (int64_t)len);
}

static int64_t gauge_cache_entries(void *arg)
{
	struct relay *r = arg;
	return (int64_t)cache_count(r->cache);
}

static int64_t gauge_cache_bytes(void *arg)
{
	struct relay *r = arg;
	return (int64_t)cache_bytes(r->cache);
}

static int64_t gauge_tier2_objects(void *arg)
{
	struct relay *r = arg;
	return (int64_t)tier2_objects(r->t2);
}

int relay_init(struct relay *r, const struct relay_config *cfg)
{
	memset(r, 0, sizeof *r);
	r->cfg = *cfg;
	pthread_mutex_init(&r->cursor_lock, NULL);

	if (trace_load(&r->trace, cfg->trace_file) < 0) {
		fprintf(stderr, "relay: cannot read trace %s\n", cfg->trace_file);
		return -1;
	}
	r->m = metrics_new();
	r->t2 = tier2_new(cfg->tier2_write_us, cfg->tier2_read_us);
	r->up = upstream_new(cfg->upstream_us);
	r->cache = cache_new(cfg->cache_entries, demote, r);
	if (!r->m || !r->t2 || !r->up || !r->cache) {
		fprintf(stderr, "relay: out of memory\n");
		return -1;
	}

	r->m_requests = metrics_counter(r->m, "requests");
	r->m_hits = metrics_counter(r->m, "cache.hits");
	r->m_tier2_hits = metrics_counter(r->m, "tier2.hits");
	r->m_misses = metrics_counter(r->m, "upstream.fetches");
	r->m_upstream_bytes = metrics_counter(r->m, "upstream.bytes");
	r->m_evictions = metrics_counter(r->m, "cache.evictions");
	r->m_demoted_bytes = metrics_counter(r->m, "tier2.demoted_bytes");
	r->m_latency = metrics_histogram(r->m, "latency_us", 4096);
	metrics_gauge(r->m, "cache.entries", gauge_cache_entries, r);
	metrics_gauge(r->m, "cache.bytes", gauge_cache_bytes, r);
	metrics_gauge(r->m, "tier2.objects", gauge_tier2_objects, r);
	return 0;
}

void relay_destroy(struct relay *r)
{
	cache_free(r->cache);
	tier2_free(r->t2);
	upstream_free(r->up);
	metrics_free(r->m);
	trace_free(&r->trace);
	pthread_mutex_destroy(&r->cursor_lock);
}

static const char *next_request(struct relay *r)
{
	const char *p = NULL;
	pthread_mutex_lock(&r->cursor_lock);
	if (r->cursor < r->trace.n)
		p = r->trace.paths[r->cursor++];
	pthread_mutex_unlock(&r->cursor_lock);
	return p;
}

static void serve(struct relay *r, const char *path, unsigned char *buf)
{
	size_t len;

	if (cache_get(r->cache, path, buf, MAX_OBJECT, &len)) {
		metrics_add(r->m, r->m_hits, 1);
		return;
	}
	if (tier2_get(r->t2, path, buf, MAX_OBJECT, &len)) {
		metrics_add(r->m, r->m_tier2_hits, 1);
	} else {
		len = upstream_fetch(r->up, path, buf, MAX_OBJECT);
		metrics_add(r->m, r->m_misses, 1);
		metrics_add(r->m, r->m_upstream_bytes, (int64_t)len);
	}
	cache_put(r->cache, path, buf, len < MAX_OBJECT ? len : MAX_OBJECT);
}

static void *worker_main(void *arg)
{
	struct relay *r = arg;
	unsigned char *buf = malloc(MAX_OBJECT);
	const char *path;

	if (!buf)
		return NULL;
	while ((path = next_request(r)) != NULL) {
		int64_t t0 = now_us();
		serve(r, path, buf);
		metrics_add(r->m, r->m_requests, 1);
		metrics_observe(r->m, r->m_latency, now_us() - t0);
	}
	free(buf);
	return NULL;
}

int relay_run(struct relay *r)
{
	pthread_t *th = calloc(r->cfg.workers, sizeof *th);
	unsigned started = 0;
	int rc = 0;

	if (!th)
		return -1;
	for (; started < r->cfg.workers; started++) {
		if (pthread_create(&th[started], NULL, worker_main, r) != 0) {
			fprintf(stderr, "relay: cannot start worker %u\n", started);
			rc = -1;
			break;
		}
	}
	for (unsigned i = 0; i < started; i++)
		pthread_join(th[i], NULL);
	free(th);
	return rc;
}
