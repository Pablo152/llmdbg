#include "reporter.h"
#include "clock.h"

#include <errno.h>
#include <string.h>
#include <time.h>

static double ratio(int64_t part, int64_t whole)
{
	return whole > 0 ? 100.0 * (double)part / (double)whole : 0.0;
}

void reporter_format(const struct metrics_snapshot *s, int64_t elapsed_us,
		     char *buf, size_t cap)
{
	int64_t req = snapshot_get(s, "requests");
	const struct metric_value *lat = snapshot_find(s, "latency_us");

	snprintf(buf, cap,
		 "[%5lld ms] requests %5lld  hit %5.1f%%  tier2 %5.1f%%  origin %5.1f%%  "
		 "evicted %5lld  cache %3lld obj %6.1f kB  p50 %.2f ms  p99 %.2f ms",
		 (long long)(elapsed_us / 1000), (long long)req,
		 ratio(snapshot_get(s, "cache.hits"), req),
		 ratio(snapshot_get(s, "tier2.hits"), req),
		 ratio(snapshot_get(s, "upstream.fetches"), req),
		 (long long)snapshot_get(s, "cache.evictions"),
		 (long long)snapshot_get(s, "cache.entries"),
		 (double)snapshot_get(s, "cache.bytes") / 1024.0,
		 lat ? (double)lat->p50 / 1000.0 : 0.0,
		 lat ? (double)lat->p99 / 1000.0 : 0.0);
}

static void *reporter_main(void *arg)
{
	struct reporter *rep = arg;
	struct metrics_snapshot snap;
	char line[256];
	struct timespec deadline;

	clock_gettime(CLOCK_MONOTONIC, &deadline);
	pthread_mutex_lock(&rep->lock);
	while (!rep->stop) {
		deadline.tv_nsec += (long)(rep->interval_us % 1000000) * 1000;
		deadline.tv_sec += rep->interval_us / 1000000 + deadline.tv_nsec / 1000000000;
		deadline.tv_nsec %= 1000000000;
		int rc = 0;
		while (!rep->stop && rc != ETIMEDOUT)
			rc = pthread_cond_timedwait(&rep->wake, &rep->lock, &deadline);
		if (rep->stop)
			break;
		pthread_mutex_unlock(&rep->lock);

		metrics_snapshot(rep->m, &snap);
		reporter_format(&snap, now_us() - rep->started_us, line, sizeof line);
		fprintf(rep->out, "%s\n", line);
		fflush(rep->out);

		pthread_mutex_lock(&rep->lock);
		rep->lines++;
	}
	pthread_mutex_unlock(&rep->lock);
	return NULL;
}

int reporter_start(struct reporter *rep, struct metrics *m, FILE *out,
		   int64_t interval_ms)
{
	pthread_condattr_t ca;

	memset(rep, 0, sizeof *rep);
	rep->m = m;
	rep->out = out;
	rep->interval_us = interval_ms * 1000;
	rep->started_us = now_us();
	pthread_mutex_init(&rep->lock, NULL);
	pthread_condattr_init(&ca);
	pthread_condattr_setclock(&ca, CLOCK_MONOTONIC);
	pthread_cond_init(&rep->wake, &ca);
	pthread_condattr_destroy(&ca);
	return pthread_create(&rep->thread, NULL, reporter_main, rep);
}

void reporter_stop(struct reporter *rep)
{
	pthread_mutex_lock(&rep->lock);
	rep->stop = 1;
	pthread_cond_signal(&rep->wake);
	pthread_mutex_unlock(&rep->lock);
	pthread_join(rep->thread, NULL);
	pthread_cond_destroy(&rep->wake);
	pthread_mutex_destroy(&rep->lock);
}
