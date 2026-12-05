#ifndef RELAY_METRICS_H
#define RELAY_METRICS_H

#include <stddef.h>
#include <stdint.h>

/*
 * A small metrics registry: counters, histograms (a window of recent
 * samples) and gauges (callbacks evaluated when a snapshot is taken).
 * All functions are thread-safe.
 */
struct metrics;

typedef int64_t (*gauge_fn)(void *arg);

struct metrics *metrics_new(void);
void metrics_free(struct metrics *m);

/* Registration returns an id for the update functions, or -1. */
int metrics_counter(struct metrics *m, const char *name);
int metrics_histogram(struct metrics *m, const char *name, unsigned window);
int metrics_gauge(struct metrics *m, const char *name, gauge_fn fn, void *arg);

void metrics_add(struct metrics *m, int id, int64_t delta);
void metrics_observe(struct metrics *m, int id, int64_t sample);

#define METRICS_MAX 32

struct metric_value {
	const char *name;
	int kind;              /* 'c', 'g' or 'h' */
	int64_t value;         /* counter or gauge value, histogram count */
	int64_t p50, p90, p99, max;
};

struct metrics_snapshot {
	unsigned n;
	struct metric_value v[METRICS_MAX];
};

/*
 * Takes a consistent snapshot of every metric.  Gauge callbacks are run
 * as part of the snapshot.
 */
void metrics_snapshot(struct metrics *m, struct metrics_snapshot *out);

/* Looks a value up by name in a snapshot; returns 0 if absent. */
int64_t snapshot_get(const struct metrics_snapshot *s, const char *name);
const struct metric_value *snapshot_find(const struct metrics_snapshot *s,
					 const char *name);

#endif
