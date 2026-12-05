/*
 * tally: aggregate point-of-sale exports per store.
 *
 *   tally [-w WORKERS] [-b LINES] [-r CENTS] FILE...
 *   tally [-w WORKERS] [-b LINES] [-r CENTS] -s COUNT [-n STORES] [-S SEED]
 *
 * With -s, a reproducible synthetic day of COUNT transactions over STORES
 * stores is generated instead of reading files; this is what the nightly
 * load test runs.
 */
#include "fx.h"
#include "queue.h"
#include "report.h"
#include "returns.h"
#include "source.h"
#include "stores.h"
#include "worker.h"

#include <errno.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define QUEUE_DEPTH 64

static void usage(void)
{
	fprintf(stderr,
		"usage: tally [-w WORKERS] [-b LINES] [-r CENTS] FILE...\n"
		"       tally [-w WORKERS] [-b LINES] [-r CENTS] -s COUNT [-n STORES] [-S SEED]\n");
	exit(2);
}

static uint64_t number(const char *s, const char *what, uint64_t lo, uint64_t hi)
{
	char *end;
	errno = 0;
	unsigned long long v = strtoull(s, &end, 10);
	if (errno || *end || v < lo || v > hi) {
		fprintf(stderr, "tally: bad %s: %s\n", what, s);
		exit(2);
	}
	return v;
}

int main(int argc, char **argv)
{
	unsigned nworkers = 4;
	struct source src = {
		.batch_lines = 500,
		.nstores = 6,
		.seed = 1,
	};
	int64_t review = 100000;   /* 1000.00 EUR */
	int c;

	while ((c = getopt(argc, argv, "w:b:r:s:n:S:")) != -1) {
		switch (c) {
		case 'w':
			nworkers = (unsigned)number(optarg, "worker count", 1, 64);
			break;
		case 'b':
			src.batch_lines = (unsigned)number(optarg, "batch size", 1, 100000);
			break;
		case 'r':
			review = (int64_t)number(optarg, "review threshold", 1, INT64_MAX);
			break;
		case 's':
			src.gen_total = number(optarg, "transaction count", 1, UINT64_C(1) << 40);
			break;
		case 'n':
			src.nstores = (unsigned)number(optarg, "store count", 1, 99);
			break;
		case 'S':
			src.seed = number(optarg, "seed", 0, UINT64_MAX);
			break;
		default:
			usage();
		}
	}
	if (src.gen_total == 0) {
		if (optind >= argc)
			usage();
		src.paths = argv + optind;
		src.npaths = argc - optind;
	} else if (optind < argc) {
		usage();
	}

	struct fx *fx = fx_load_default();
	struct store_table stores;
	struct returns returns;
	struct queue q;
	pthread_barrier_t start;

	if (!fx || queue_init(&q, QUEUE_DEPTH) < 0) {
		fprintf(stderr, "tally: out of memory\n");
		return 2;
	}
	stores_init(&stores);
	returns_init(&returns, review);
	pthread_barrier_init(&start, NULL, nworkers + 1);

	struct worker *w = calloc(nworkers, sizeof *w);
	if (!w) {
		fprintf(stderr, "tally: out of memory\n");
		return 2;
	}
	for (unsigned i = 0; i < nworkers; i++) {
		w[i].id = i;
		w[i].q = &q;
		w[i].stores = &stores;
		w[i].returns = &returns;
		w[i].fx = fx;
		w[i].start = &start;
		if (worker_start(&w[i]) != 0) {
			fprintf(stderr, "tally: cannot start worker %u\n", i);
			return 2;
		}
	}

	/* prime the queue, then let the workers go */
	struct batch *b = NULL;
	size_t queued = 0;
	while (queued < QUEUE_DEPTH && (b = source_next(&src)) != NULL) {
		queue_push(&q, b);
		queued++;
	}
	pthread_barrier_wait(&start);
	if (b) {
		while ((b = source_next(&src)) != NULL)
			queue_push(&q, b);
	}
	queue_close(&q);

	uint64_t lines = 0, malformed = 0, unknown = 0;
	for (unsigned i = 0; i < nworkers; i++) {
		worker_join(&w[i]);
		lines += w[i].lines;
		malformed += w[i].malformed;
		unknown += w[i].unknown_currency;
	}

	printf("tally: %" PRIu64 " lines, %" PRIu64 " malformed, %" PRIu64
	       " in unknown currencies, %u workers\n\n", lines, malformed, unknown,
	       nworkers);
	report_stores(stdout, &stores);
	report_returns(stdout, &returns);
	printf("\n");
	int bad = report_self_check(stdout, &stores, &returns, w, nworkers);

	free(w);
	pthread_barrier_destroy(&start);
	returns_destroy(&returns);
	stores_free(&stores);
	queue_destroy(&q);
	fx_free(fx);
	return bad ? 1 : 0;
}
