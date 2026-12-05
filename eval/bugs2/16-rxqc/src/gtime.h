/*
 * gtime.h - GPS time.
 *
 * Times are kept as milliseconds since the GPS epoch (1980-01-06 00:00:00)
 * in the GPS time scale.
 */
#ifndef RXQC_GTIME_H
#define RXQC_GTIME_H

#include "types.h"

#define DAY_MS 86400000LL
#define WEEK_MS (7 * DAY_MS)

struct cal {
	int year, month, day;
	int hour, min, sec, msec;
	int doy;		/* day of year, 1..366 */
	int wday;		/* 0 = Sunday */
};

s64 gps_ms(u32 week, u32 tow_ms);
u32 gps_week_of(s64 ms);

void ms_to_cal(s64 ms, struct cal *c);
s64 cal_to_ms(int year, int month, int day);

int gps_utc_offset(s64 ms);
s64 gps_to_utc(s64 ms);

void fmt_datetime(char *buf, size_t n, s64 ms);
void fmt_hms(char *buf, size_t n, s64 ms);
void fmt_duration(char *buf, size_t n, s64 ms);

#endif
