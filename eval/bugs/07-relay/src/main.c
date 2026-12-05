/*
 * relay: replay a request trace through the edge relay's two-tier cache.
 *
 *   relay [-w WORKERS] [-c ENTRIES] [-i REPORT_MS] [-u ORIGIN_US]
 *         [-W TIER2_WRITE_US] [-R TIER2_READ_US] TRACE
 *
 * Used to size the first-tier cache: run a production trace with a few
 * cache sizes and compare hit rates and tail latency.
 */
#include "clock.h"
#include "relay.h"
#include "reporter.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

static void usage(void)
{
	fprintf(stderr, "usage: relay [-w WORKERS] [-c ENTRIES] [-i REPORT_MS] "
		"[-u ORIGIN_US] [-W TIER2_WRITE_US] [-R TIER2_READ_US] TRACE\n");
	exit(2);
}

static long long number(const char *s, const char *what, long long lo,
			long long hi)
{
	char *end;
	errno = 0;
	long long v = strtoll(s, &end, 10);
	if (errno || *end || v < lo || v > hi) {
		fprintf(stderr, "relay: bad %s: %s\n", what, s);
		exit(2);
	}
	return v;
}

int main(int argc, char **argv)
{
	struct relay_config cfg = {
		.workers = 4,
		.cache_entries = 128,
		.upstream_us = 400,
		.tier2_write_us = 250,
		.tier2_read_us = 60,
		.report_ms = 50,
	};
	int c;

	while ((c = getopt(argc, argv, "w:c:i:u:W:R:")) != -1) {
		switch (c) {
		case 'w':
			cfg.workers = (unsigned)number(optarg, "worker count", 1, 256);
			break;
		case 'c':
			cfg.cache_entries = (size_t)number(optarg, "cache size", 1, 1 << 20);
			break;
		case 'i':
			cfg.report_ms = number(optarg, "report interval", 1, 60000);
			break;
		case 'u':
			cfg.upstream_us = number(optarg, "origin latency", 0, 10000000);
			break;
		case 'W':
			cfg.tier2_write_us = number(optarg, "tier2 write latency", 0, 10000000);
			break;
		case 'R':
			cfg.tier2_read_us = number(optarg, "tier2 read latency", 0, 10000000);
			break;
		default:
			usage();
		}
	}
	if (optind != argc - 1)
		usage();
	cfg.trace_file = argv[optind];

	struct relay r;
	if (relay_init(&r, &cfg) < 0)
		return 1;

	printf("relay: %zu requests from %s, %u workers\n", r.trace.n,
	       cfg.trace_file, cfg.workers);
	printf("relay: cache %zu entries, tier2 write %lld us / read %lld us, "
	       "origin %lld us\n", cfg.cache_entries, (long long)cfg.tier2_write_us,
	       (long long)cfg.tier2_read_us, (long long)cfg.upstream_us);
	fflush(stdout);

	struct reporter rep;
	int64_t t0 = now_us();
	if (reporter_start(&rep, r.m, stdout, cfg.report_ms) != 0) {
		fprintf(stderr, "relay: cannot start reporter\n");
		return 1;
	}
	int rc = relay_run(&r);
	reporter_stop(&rep);
	int64_t elapsed = now_us() - t0;

	struct metrics_snapshot snap;
	char line[256];
	metrics_snapshot(r.m, &snap);
	reporter_format(&snap, elapsed, line, sizeof line);
	printf("%s\n", line);
	printf("relay: done: %lld requests in %.2f s, %lld evictions, "
	       "%lld objects in tier2\n",
	       (long long)snapshot_get(&snap, "requests"), (double)elapsed / 1e6,
	       (long long)snapshot_get(&snap, "cache.evictions"),
	       (long long)snapshot_get(&snap, "tier2.objects"));

	relay_destroy(&r);
	return rc ? 1 : 0;
}
