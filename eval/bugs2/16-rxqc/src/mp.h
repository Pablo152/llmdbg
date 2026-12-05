/*
 * mp.h - code multipath from dual-frequency code and phase (MP1/MP2).
 */
#ifndef RXQC_MP_H
#define RXQC_MP_H

#include "decode.h"
#include "gnss.h"

struct mp_arc {
	int active;
	u32 last_ep;
	u32 lock_a, lock_b;
	u32 n;
	double ref_a, ref_b;
	double sum_a, sumsq_a;
	double sum_b, sumsq_b;
};

struct mp_sys {
	double ss_a, ss_b;	/* squared deviations from the arc means */
	u64 dof;
	u32 arcs;		/* arcs used */
	u32 short_arcs;		/* arcs too short to use */
	u32 jumps;		/* arcs ended by a jump in the combination */
};

struct mp_state {
	struct mp_arc arc[NSAT_ALL];
	struct mp_sys sys[XRB_NSYS];
	u32 min_arc;		/* epochs */
	double jump;		/* m */
};

void mp_init(struct mp_state *m, u32 min_arc);
void mp_epoch(struct mp_state *m, u32 ep, const struct epoch *e);
void mp_finish(struct mp_state *m);
/* RMS of MP for the first (which = 0) or second signal of the pair, m. */
double mp_rms(const struct mp_state *m, int sys, int which);

#endif
