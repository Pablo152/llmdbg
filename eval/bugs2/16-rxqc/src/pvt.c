/*
 * pvt.c - statistics of the receiver's own position fixes.
 */
#include <math.h>
#include <string.h>

#include "pvt.h"

#define WGS84_A 6378137.0
#define WGS84_F (1.0 / 298.257223563)

void pvt_init(struct pvt_stats *p)
{
	memset(p, 0, sizeof *p);
	vec_init(&p->fixes, sizeof(struct pvt_fix));
	rs_init(&p->pdop);
	rs_init(&p->nsv);
}

void pvt_free(struct pvt_stats *p)
{
	vec_free(&p->fixes);
}

void pvt_add(struct pvt_stats *p, const struct pvt_fix *fx)
{
	p->total++;
	p->by_fix[fx->fix]++;
	if (fx->fix == XRB_FIX_NONE)
		return;
	*(struct pvt_fix *)vec_push(&p->fixes) = *fx;
	rs_add(&p->pdop, fx->pdop);
	rs_add(&p->nsv, fx->nsv);
}

void ecef_to_geo(const double xyz[3], double *lat, double *lon, double *hgt)
{
	double e2 = WGS84_F * (2.0 - WGS84_F);
	double p = sqrt(xyz[0] * xyz[0] + xyz[1] * xyz[1]);
	double phi = atan2(xyz[2], p * (1.0 - e2));
	double n = WGS84_A, h = 0.0;
	int i;

	for (i = 0; i < 10; i++) {
		double s = sin(phi);
		double prev = phi;

		n = WGS84_A / sqrt(1.0 - e2 * s * s);
		h = p / cos(phi) - n;
		phi = atan2(xyz[2], p * (1.0 - e2 * n / (n + h)));
		if (fabs(phi - prev) < 1e-13)
			break;
	}
	*lat = phi;
	*lon = atan2(xyz[1], xyz[0]);
	*hgt = p / cos(phi) - n;
}

void ecef_to_enu(const double d[3], double lat, double lon, double enu[3])
{
	double sl = sin(lat), cl = cos(lat), so = sin(lon), co = cos(lon);

	enu[0] = -so * d[0] + co * d[1];
	enu[1] = -sl * co * d[0] - sl * so * d[1] + cl * d[2];
	enu[2] = cl * co * d[0] + cl * so * d[1] + sl * d[2];
}

void pvt_finish(struct pvt_stats *p, const double nominal[3])
{
	const struct pvt_fix *f0;
	double sum[3] = { 0, 0, 0 }, ss[3] = { 0, 0, 0 };
	size_t i;
	int k;

	if (p->fixes.n == 0)
		return;
	/* sums relative to the first fix keep the precision */
	f0 = vec_at(&p->fixes, 0);
	for (i = 0; i < p->fixes.n; i++) {
		const struct pvt_fix *f = vec_at(&p->fixes, i);

		for (k = 0; k < 3; k++)
			sum[k] += f->pos[k] - f0->pos[k];
	}
	for (k = 0; k < 3; k++)
		p->mean[k] = f0->pos[k] + sum[k] / (double)p->fixes.n;
	ecef_to_geo(p->mean, &p->lat, &p->lon, &p->hgt);
	p->have_mean = 1;

	for (i = 0; i < p->fixes.n; i++) {
		const struct pvt_fix *f = vec_at(&p->fixes, i);
		double d[3], enu[3], hd;

		for (k = 0; k < 3; k++)
			d[k] = f->pos[k] - p->mean[k];
		ecef_to_enu(d, p->lat, p->lon, enu);
		for (k = 0; k < 3; k++)
			ss[k] += enu[k] * enu[k];
		hd = sqrt(enu[0] * enu[0] + enu[1] * enu[1]);
		if (hd > p->max_hdev)
			p->max_hdev = hd;
	}
	for (k = 0; k < 3; k++)
		p->sd_enu[k] = p->fixes.n > 1 ? sqrt(ss[k] / (double)(p->fixes.n - 1)) : 0.0;

	if (nominal && (nominal[0] != 0.0 || nominal[1] != 0.0 || nominal[2] != 0.0)) {
		double d[3];

		for (k = 0; k < 3; k++)
			d[k] = p->mean[k] - nominal[k];
		ecef_to_enu(d, p->lat, p->lon, p->offset_enu);
		p->have_offset = 1;
	}
}
