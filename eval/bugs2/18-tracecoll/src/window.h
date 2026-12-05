/* window.h - events per simulated second over a sliding window, and the
 * busiest second seen */
#ifndef WINDOW_H
#define WINDOW_H

#include <stdint.h>

#define WINDOW_SECS	64u

struct window {
	int started;
	int finished;
	uint64_t first;			/* first second seen */
	uint64_t head;			/* newest second seen */
	uint32_t count[WINDOW_SECS];	/* second s is in count[s % WINDOW_SECS] */
	uint64_t peak_count;
	uint64_t peak_sec;
	uint64_t seconds;		/* seconds retired from the window */
};

void window_init(struct window *w);

/* One event at simulated time usec; times must not go backwards. */
void window_add(struct window *w, uint64_t usec);

/* Events in the last n seconds up to and including the newest one. */
uint64_t window_recent(const struct window *w, unsigned n);

/* Retire the seconds still in the window, so peak_* cover all events; the
 * counts stay for window_recent(). */
void window_finish(struct window *w);

#endif
