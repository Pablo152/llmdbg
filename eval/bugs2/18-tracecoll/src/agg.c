/* agg.c - what the collector accumulates per channel */
#include "agg.h"

#include <string.h>

#include "crc32c.h"

void agg_init(struct agg_chan *a)
{
	memset(a, 0, sizeof(*a));
	a->min = INT32_MAX;
	a->max = INT32_MIN;
	hist_init(&a->hist);
	recent_init(&a->recent);
}

void agg_add(struct agg_chan *a, uint64_t t, uint32_t seq, int32_t value,
	     const unsigned char *payload, size_t plen)
{
	if (a->events == 0)
		a->first_t = t;
	a->events++;
	a->sum += value;
	if (value < a->min)
		a->min = value;
	if (value > a->max)
		a->max = value;
	a->last_t = t;
	hist_add(&a->hist, value);
	if (recent_count(&a->recent) == RECENT_LEN) {
		int64_t mean = recent_mean_x100(&a->recent);

		if (mean > 0 && (int64_t)value * 100 > mean * AGG_SPIKE_FACTOR)
			a->spikes++;
	}
	recent_push(&a->recent, t, seq, value);
	if (plen > 0) {
		a->payload_bytes += plen;
		a->payload_crc += crc32c(payload, plen);
	}
}

int64_t agg_mean_x100(const struct agg_chan *a)
{
	int64_t n = (int64_t)a->events;
	int64_t s;

	if (n == 0)
		return 0;
	s = a->sum * 100;
	if (s >= 0)
		return (s + n / 2) / n;
	return -((-s + n / 2) / n);
}

uint64_t agg_rate_x10(const struct agg_chan *a)
{
	uint64_t span = a->last_t - a->first_t;

	if (a->events < 2 || span == 0)
		return 0;
	/* (events - 1) intervals over span microseconds. */
	return ((a->events - 1) * 10000000u + span / 2) / span;
}
