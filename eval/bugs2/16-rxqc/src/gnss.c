/*
 * gnss.c - lookups in the signal and satellite tables (sigtab.c).
 */
#include <stdio.h>

#include "gnss.h"

extern const struct sys_info sys_table[XRB_NSYS];
extern const s8 glo_fcn_table[24];
extern const u8 bds_orbit_table[63];

const struct sys_info *sys_get(int sys)
{
	if (sys < 0 || sys >= XRB_NSYS)
		return NULL;
	return &sys_table[sys];
}

const char *sys_name(int sys)
{
	const struct sys_info *si = sys_get(sys);

	return si ? si->name : "???";
}

char sys_letter(int sys)
{
	const struct sys_info *si = sys_get(sys);

	return si ? si->letter : '?';
}

const struct sig_info *sig_lookup(int sys, int code)
{
	const struct sys_info *si = sys_get(sys);

	if (!si || code < 0 || code >= si->nsig)
		return NULL;
	return &si->sig[code];
}

const char *sig_name(int sys, int code)
{
	const struct sig_info *s = sig_lookup(sys, code);

	return s ? s->name : "?";
}

int sat_valid(int sys, int prn)
{
	const struct sys_info *si = sys_get(sys);

	return si && prn >= 1 && prn <= si->max_prn;
}

void sat_name(char *buf, size_t n, int sys, int prn)
{
	if (prn < 0 || prn > 99)
		prn = 0;
	snprintf(buf, n, "%c%02d", sys_letter(sys), prn);
}

/*
 * GLONASS frequency channel of a slot.  Returns 0 and sets *k, or -1 if the
 * slot is not in the table.
 */
int glo_channel(int prn, int *k)
{
	if (prn < 1 || prn > (int)ARRAY_SIZE(glo_fcn_table))
		return -1;
	*k = glo_fcn_table[prn - 1];
	return 0;
}

enum orbit_class bds_orbit(int prn)
{
	if (prn < 1 || prn > (int)ARRAY_SIZE(bds_orbit_table))
		return ORBIT_MEO;
	return (enum orbit_class)bds_orbit_table[prn - 1];
}

double sig_freq(int sys, int code, int prn)
{
	const struct sig_info *s = sig_lookup(sys, code);
	int k = 0;

	if (!s)
		return 0.0;
	if (s->df != 0.0) {
		if (glo_channel(prn, &k) < 0)
			return 0.0;
		return s->f0 + k * s->df;
	}
	return s->f0;
}
