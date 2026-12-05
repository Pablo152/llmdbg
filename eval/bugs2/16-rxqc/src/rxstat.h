/*
 * rxstat.h - receiver health from status and event records.
 */
#ifndef RXQC_RXSTAT_H
#define RXQC_RXSTAT_H

#include "decode.h"

struct rx_stats {
	u32 nstatus;
	struct runstat temp;
	struct runstat supply;
	struct runstat cpu;
	struct runstat ant_current;
	u32 restarts;		/* uptime went backwards */
	int have_uptime;
	u32 last_uptime;
	u32 max_uptime;
	u32 ant_faults;		/* status records with an antenna fault */
	u32 overtemp;
	u32 low_memory;
	u8 trk_max[XRB_NSYS];	/* most satellites tracked at once */
	u64 trk_seen[XRB_NSYS];	/* satellites tracked at some time */
	struct vec events;	/* struct rx_event */
};

void rx_init(struct rx_stats *rx);
void rx_free(struct rx_stats *rx);
void rx_status_add(struct rx_stats *rx, const struct rx_status *st);
void rx_event_add(struct rx_stats *rx, const struct rx_event *ev);
int rx_tracked(const struct rx_stats *rx, int sys);

#endif
