/*
 * decode.h - record bodies converted to host structures.
 */
#ifndef RXQC_DECODE_H
#define RXQC_DECODE_H

#include "reader.h"
#include "util.h"

struct station_info {
	char marker[17];
	char number[17];
	char receiver[17];
	char rx_serial[17];
	char firmware[17];
	char antenna[17];
	char radome[9];
	double approx[3];
	double ant_delta[3];	/* H, E, N */
	u32 interval_ms;
	u16 week;
	u32 tow_start_ms;
	u32 duration_s;
	u8 systems;
	u8 elev_mask;
};

struct obs {
	u8 sys, prn, sig, flags;
	double cn0;		/* dB-Hz */
	u32 lock;		/* s */
	double pr;		/* m */
	double cp;		/* cycles */
};

struct epoch {
	s64 t;			/* GPS ms */
	u8 flags;
	u8 nsat;
	u16 nobs_rec;		/* observations announced by the record */
	u16 nobs;		/* observations decoded */
	u16 dropped;		/* invalid or duplicate observations */
	int partial;
	s32 clk_bias;
	s16 clk_drift;
	struct obs *obs;
	u32 cap;
};

struct pvt_fix {
	s64 t;
	u8 fix;
	u8 nsv;
	double pos[3];
	double vel[3];
	double clk_bias;
	double pdop;
	double hacc, vacc;
};

struct rx_status {
	s64 t;
	double temp;		/* degC */
	double supply;		/* V */
	u32 uptime;
	u16 ant_current;
	u8 ntrk[XRB_NSYS];
	u8 cpu;
	u8 flags;
	u64 trk_mask[XRB_NSYS];
};

struct rx_event {
	s64 t;
	u16 code;
	s32 arg;
	char text[64];
};

struct sum_entry {
	u8 sys, prn, sig;
	u32 nobs;
};

struct rx_summary {
	s64 t_first, t_last;
	u32 nepochs;
	u64 nobs;
	u16 nent;		/* entries announced */
	int partial;
	struct vec ent;		/* struct sum_entry */
};

int decode_station(const struct xrb_rec *rec, struct station_info *si);
int decode_epoch(const struct xrb_rec *rec, struct epoch *ep);
int decode_pvt(const struct xrb_rec *rec, struct pvt_fix *fx);
int decode_status(const struct xrb_rec *rec, struct rx_status *st);
int decode_event(const struct xrb_rec *rec, struct rx_event *ev);
int decode_summary(const struct xrb_rec *rec, struct rx_summary *sum);

void epoch_init(struct epoch *ep);
void epoch_free(struct epoch *ep);
void summary_init(struct rx_summary *sum);
void summary_free(struct rx_summary *sum);

#endif
