/*
 * gtime.c - GPS time and calendar conversion.
 */
#include <stdio.h>

#include "gtime.h"

/* Days from 1970-01-01 to the given civil date (proleptic Gregorian). */
static s64 days_from_civil(int y, int m, int d)
{
	s64 era, yoe, doy, doe;

	y -= m <= 2;
	era = (y >= 0 ? y : y - 399) / 400;
	yoe = y - era * 400;
	doy = (153 * (m + (m > 2 ? -3 : 9)) + 2) / 5 + d - 1;
	doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
	return era * 146097 + doe - 719468;
}

static void civil_from_days(s64 z, int *y, int *m, int *d)
{
	s64 era, doe, yoe, doy, mp;

	z += 719468;
	era = (z >= 0 ? z : z - 146096) / 146097;
	doe = z - era * 146097;
	yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
	doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
	mp = (5 * doy + 2) / 153;
	*d = (int)(doy - (153 * mp + 2) / 5 + 1);
	*m = (int)(mp < 10 ? mp + 3 : mp - 9);
	*y = (int)(yoe + era * 400 + (*m <= 2));
}

/* 1980-01-06 counted from 1970-01-01 */
#define GPS_EPOCH_DAYS 3657

s64 gps_ms(u32 week, u32 tow_ms)
{
	return (s64)week * WEEK_MS + tow_ms;
}

u32 gps_week_of(s64 ms)
{
	return (u32)(ms / WEEK_MS);
}

s64 cal_to_ms(int year, int month, int day)
{
	return (days_from_civil(year, month, day) - GPS_EPOCH_DAYS) * DAY_MS;
}

void ms_to_cal(s64 ms, struct cal *c)
{
	s64 days = ms / DAY_MS;
	s64 rem = ms % DAY_MS;

	if (rem < 0) {
		rem += DAY_MS;
		days--;
	}
	civil_from_days(days + GPS_EPOCH_DAYS, &c->year, &c->month, &c->day);
	c->hour = (int)(rem / 3600000);
	c->min = (int)(rem / 60000 % 60);
	c->sec = (int)(rem / 1000 % 60);
	c->msec = (int)(rem % 1000);
	c->doy = (int)(days_from_civil(c->year, c->month, c->day) -
		       days_from_civil(c->year, 1, 1)) + 1;
	c->wday = (int)((days + GPS_EPOCH_DAYS + 4) % 7);
}

/*
 * GPS - UTC.  Generated from IERS Bulletin C 71 (January 2026): no leap
 * second is scheduled before 2026-12-31.
 */
static const struct {
	short year;
	char month, day;
	char offset;
} leap_table[] = {
	{ 1981, 7, 1, 1 },  { 1982, 7, 1, 2 },  { 1983, 7, 1, 3 },
	{ 1985, 7, 1, 4 },  { 1988, 1, 1, 5 },  { 1990, 1, 1, 6 },
	{ 1991, 1, 1, 7 },  { 1992, 7, 1, 8 },  { 1993, 7, 1, 9 },
	{ 1994, 7, 1, 10 }, { 1996, 1, 1, 11 }, { 1997, 7, 1, 12 },
	{ 1999, 1, 1, 13 }, { 2006, 1, 1, 14 }, { 2009, 1, 1, 15 },
	{ 2012, 7, 1, 16 }, { 2015, 7, 1, 17 }, { 2017, 1, 1, 18 },
};

int gps_utc_offset(s64 ms)
{
	int off = 0;
	size_t i;

	for (i = 0; i < ARRAY_SIZE(leap_table); i++) {
		s64 t = cal_to_ms(leap_table[i].year, leap_table[i].month,
				  leap_table[i].day) + leap_table[i].offset * 1000LL;

		if (ms < t)
			break;
		off = leap_table[i].offset;
	}
	return off;
}

s64 gps_to_utc(s64 ms)
{
	return ms - gps_utc_offset(ms) * 1000LL;
}

void fmt_datetime(char *buf, size_t n, s64 ms)
{
	struct cal c;

	ms_to_cal(ms, &c);
	snprintf(buf, n, "%04d-%02d-%02d %02d:%02d:%02d", c.year % 10000, c.month,
		 c.day, c.hour, c.min, c.sec);
}

void fmt_hms(char *buf, size_t n, s64 ms)
{
	struct cal c;

	ms_to_cal(ms, &c);
	snprintf(buf, n, "%02d:%02d:%02d", c.hour, c.min, c.sec);
}

void fmt_duration(char *buf, size_t n, s64 ms)
{
	s64 s = ms / 1000;

	if (s >= 86400)
		snprintf(buf, n, "%lldd %02lldh", s / 86400, s % 86400 / 3600);
	else if (s >= 3600)
		snprintf(buf, n, "%lldh %02lldm", s / 3600, s % 3600 / 60);
	else if (s >= 60)
		snprintf(buf, n, "%lldm %02llds", s / 60, s % 60);
	else
		snprintf(buf, n, "%llds", s);
}
