/*
 * gnss.h - satellite systems, signals and satellites.
 */
#ifndef RXQC_GNSS_H
#define RXQC_GNSS_H

#include "types.h"
#include "xrb.h"

#define MAX_PRN 64
#define CLIGHT 299792458.0

/* Orbit class, used for BeiDou */
enum orbit_class {
	ORBIT_MEO,
	ORBIT_IGSO,
	ORBIT_GEO,
};

struct sig_info {
	u8 sys;
	u8 code;		/* struct xrb_obs.sig */
	const char *rinex;	/* RINEX 3 observation code, e.g. "1C" */
	const char *name;	/* short name for reports */
	double f0;		/* carrier frequency, Hz */
	double df;		/* GLONASS FDMA channel spacing, Hz */
};

struct sys_info {
	u8 sys;
	char letter;
	const char *name;
	u8 max_prn;
	u8 nsig;
	const struct sig_info *sig;
	u8 mp_a, mp_b;		/* signal codes used for the multipath combination */
};

const struct sys_info *sys_get(int sys);
const char *sys_name(int sys);
char sys_letter(int sys);

const struct sig_info *sig_lookup(int sys, int code);
const char *sig_name(int sys, int code);

int sat_valid(int sys, int prn);
void sat_name(char *buf, size_t n, int sys, int prn);
int glo_channel(int prn, int *k);
enum orbit_class bds_orbit(int prn);

double sig_freq(int sys, int code, int prn);

/* Satellites are numbered 0 .. NSAT_ALL-1 across all systems. */
#define NSAT_ALL (XRB_NSYS * MAX_PRN)

static inline int sat_index(int sys, int prn)
{
	return sys * MAX_PRN + (prn - 1);
}

static inline int sat_sys(int idx)
{
	return idx / MAX_PRN;
}

static inline int sat_prn(int idx)
{
	return idx % MAX_PRN + 1;
}

#endif
