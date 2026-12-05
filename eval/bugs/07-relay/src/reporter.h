#ifndef RELAY_REPORTER_H
#define RELAY_REPORTER_H

#include <pthread.h>
#include <stdint.h>
#include <stdio.h>

#include "metrics.h"

/* Prints a one-line status every interval while the relay runs. */
struct reporter {
	pthread_t thread;
	struct metrics *m;
	FILE *out;
	int64_t interval_us;
	int64_t started_us;
	pthread_mutex_t lock;
	pthread_cond_t wake;
	int stop;
	unsigned lines;
};

int reporter_start(struct reporter *rep, struct metrics *m, FILE *out,
		   int64_t interval_ms);
void reporter_stop(struct reporter *rep);

/* Formats the status line for a snapshot (also used for the summary). */
void reporter_format(const struct metrics_snapshot *s, int64_t elapsed_us,
		     char *buf, size_t cap);

#endif
