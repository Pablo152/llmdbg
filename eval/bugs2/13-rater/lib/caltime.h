// Calendar arithmetic shared by the compiler (date literals) and the host
// (call timestamps).  Times are seconds since 2000-01-01 00:00:00 in the
// tariff's local time; there is no time zone or daylight-saving handling.
#pragma once

#include <cstdint>

namespace trl {

constexpr int64_t kSecondsPerDay = 86400;

// Day number relative to 2000-01-01 (day 0) in the proleptic Gregorian calendar.
int64_t days_from_civil(int y, int m, int d);
void civil_from_days(int64_t days, int *y, int *m, int *d);
bool valid_date(int y, int m, int d);
int days_in_month(int y, int m);
// ISO weekday of a day number: 1 = Monday ... 7 = Sunday.
int weekday_of_day(int64_t days);

} // namespace trl
