/*
 * rxstat.c - receiver health from status and event records.
 */
#include <string.h>

#include "rxstat.h"

void rx_init(struct rx_stats *rx)
{
	memset(rx, 0, sizeof *rx);
	rs_init(&rx->temp);
	rs_init(&rx->supply);
	rs_init(&rx->cpu);
	rs_init(&rx->ant_current);
	vec_init(&rx->events, sizeof(struct rx_event));
}

void rx_free(struct rx_stats *rx)
{
	vec_free(&rx->events);
}

static int popcount64(u64 v)
{
	int n = 0;

	while (v) {
		v &= v - 1;
		n++;
	}
	return n;
}

void rx_status_add(struct rx_stats *rx, const struct rx_status *st)
{
	int i;

	rx->nstatus++;
	rs_add(&rx->temp, st->temp);
	rs_add(&rx->supply, st->supply);
	rs_add(&rx->cpu, st->cpu);
	rs_add(&rx->ant_current, st->ant_current);
	if (rx->have_uptime && st->uptime < rx->last_uptime)
		rx->restarts++;
	rx->have_uptime = 1;
	rx->last_uptime = st->uptime;
	if (st->uptime > rx->max_uptime)
		rx->max_uptime = st->uptime;
	if (st->flags & (XRB_SF_ANT_OPEN | XRB_SF_ANT_SHORT))
		rx->ant_faults++;
	if (st->flags & XRB_SF_OVERTEMP)
		rx->overtemp++;
	if (st->flags & XRB_SF_LOW_MEMORY)
		rx->low_memory++;
	for (i = 0; i < XRB_NSYS; i++) {
		if (st->ntrk[i] > rx->trk_max[i])
			rx->trk_max[i] = st->ntrk[i];
		rx->trk_seen[i] |= st->trk_mask[i];
	}
}

void rx_event_add(struct rx_stats *rx, const struct rx_event *ev)
{
	*(struct rx_event *)vec_push(&rx->events) = *ev;
}

int rx_tracked(const struct rx_stats *rx, int sys)
{
	return popcount64(rx->trk_seen[sys]);
}
