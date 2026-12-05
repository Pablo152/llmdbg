/* agg.h - what the collector accumulates per channel */
#ifndef AGG_H
#define AGG_H

#include <stddef.h>
#include <stdint.h>

#include "hist.h"
#include "recent.h"

/* A value is a spike if it exceeds this many times the mean of the
 * channel's last RECENT_LEN values. */
#define AGG_SPIKE_FACTOR 4

struct agg_chan {
	uint64_t events;
	int64_t sum;
	int32_t min;
	int32_t max;
	uint64_t payload_bytes;
	uint64_t payload_crc;	/* sum of the CRC-32C of each payload */
	uint64_t first_t;
	uint64_t last_t;
	uint64_t spikes;	/* values far above the recent mean */
	struct hist hist;
	struct recent recent;
};

void agg_init(struct agg_chan *a);
void agg_add(struct agg_chan *a, uint64_t t, uint32_t seq, int32_t value,
	     const unsigned char *payload, size_t plen);

/* Mean times 100, rounded; 0 if there are no events. */
int64_t agg_mean_x100(const struct agg_chan *a);

/* Events per simulated second over the channel's active time, times 10. */
uint64_t agg_rate_x10(const struct agg_chan *a);

#endif
