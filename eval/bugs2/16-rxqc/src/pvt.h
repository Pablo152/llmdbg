/*
 * pvt.h - statistics of the receiver's own position fixes.
 */
#ifndef RXQC_PVT_H
#define RXQC_PVT_H

#include "decode.h"

struct pvt_stats {
	struct vec fixes;	/* struct pvt_fix, fixes with a position */
	u32 total;
	u32 by_fix[XRB_FIX_RTK_FIXED + 1];
	struct runstat pdop;
	struct runstat nsv;
	int have_mean;
	double mean[3];		/* ECEF, m */
	double lat, lon, hgt;	/* of the mean: rad, rad, m */
	double sd_enu[3];	/* m */
	double max_hdev;	/* largest horizontal deviation from the mean */
	int have_offset;
	double offset_enu[3];	/* mean minus the nominal position */
};

void pvt_init(struct pvt_stats *p);
void pvt_free(struct pvt_stats *p);
void pvt_add(struct pvt_stats *p, const struct pvt_fix *fx);
void pvt_finish(struct pvt_stats *p, const double nominal[3]);

void ecef_to_geo(const double xyz[3], double *lat, double *lon, double *hgt);
void ecef_to_enu(const double d[3], double lat, double lon, double enu[3]);

#endif
