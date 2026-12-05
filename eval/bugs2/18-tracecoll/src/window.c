/* window.c - events per simulated second over a sliding window
 *
 * The window holds the counts of the newest WINDOW_SECS seconds.  When time
 * moves on, the oldest seconds drop out ("retire") and only then take part
 * in the search for the busiest second, so ties go to the earliest second.
 */
#include "window.h"

#include <string.h>

#include "util.h"

void window_init(struct window *w)
{
	memset(w, 0, sizeof(*w));
}

static void retire(struct window *w, uint64_t sec, uint32_t n)
{
	w->seconds++;
	if (n > w->peak_count) {
		w->peak_count = n;
		w->peak_sec = sec;
	}
}

/* Retire every second still held, oldest first; empty the window if
 * clear is set. */
static void retire_all(struct window *w, int clear)
{
	uint64_t s = w->head >= w->first + WINDOW_SECS - 1 ?
		     w->head - (WINDOW_SECS - 1) : w->first;

	for (; s <= w->head; s++) {
		unsigned i = (unsigned)(s % WINDOW_SECS);

		retire(w, s, w->count[i]);
		if (clear)
			w->count[i] = 0;
	}
}

void window_add(struct window *w, uint64_t usec)
{
	uint64_t sec = usec / 1000000u;

	if (!w->started) {
		w->started = 1;
		w->first = sec;
		w->head = sec;
	}
	if (w->finished)
		die("window: event after the end");
	if (sec < w->head)
		die("window: time went back from %llu s to %llu s",
		    (unsigned long long)w->head, (unsigned long long)sec);
	if (sec - w->head >= WINDOW_SECS) {
		/* Everything in the window is older than the new second's
		 * window; the seconds in between had no events. */
		retire_all(w, 1);
		w->seconds += sec - w->head - WINDOW_SECS;
		w->first = sec - (WINDOW_SECS - 1);
		w->head = sec;
	}
	while (w->head < sec) {
		uint64_t next = w->head + 1;
		unsigned i = (unsigned)(next % WINDOW_SECS);

		if (next >= w->first + WINDOW_SECS)
			retire(w, next - WINDOW_SECS, w->count[i]);
		w->count[i] = 0;
		w->head = next;
	}
	w->count[sec % WINDOW_SECS]++;
}

uint64_t window_recent(const struct window *w, unsigned n)
{
	uint64_t sum = 0, s;
	unsigned k;

	if (!w->started)
		return 0;
	if (n > WINDOW_SECS)
		n = WINDOW_SECS;
	for (k = 0, s = w->head; k < n; k++, s--) {
		sum += w->count[s % WINDOW_SECS];
		if (s == w->first)
			break;
	}
	return sum;
}

void window_finish(struct window *w)
{
	if (w->started && !w->finished) {
		retire_all(w, 0);
		w->finished = 1;
	}
}
