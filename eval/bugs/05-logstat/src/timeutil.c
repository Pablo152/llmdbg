#include "timeutil.h"

#include <stdio.h>
#include <string.h>

static const char months[12][4] = {
	"Jan", "Feb", "Mar", "Apr", "May", "Jun",
	"Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
};

/* Howard Hinnant's days_from_civil: days since 1970-01-01. */
static int64_t days_from_civil(int64_t y, unsigned m, unsigned d)
{
	y -= m <= 2;
	const int64_t era = (y >= 0 ? y : y - 399) / 400;
	const unsigned yoe = (unsigned)(y - era * 400);
	const unsigned doy = (153 * (m + (m > 2 ? -3 : 9)) + 2) / 5 + d - 1;
	const unsigned doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
	return era * 146097 + (int64_t)doe - 719468;
}

static void civil_from_days(int64_t z, int *yy, unsigned *mm, unsigned *dd)
{
	z += 719468;
	const int64_t era = (z >= 0 ? z : z - 146096) / 146097;
	const unsigned doe = (unsigned)(z - era * 146097);
	const unsigned yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
	const int64_t y = (int64_t)yoe + era * 400;
	const unsigned doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
	const unsigned mp = (5 * doy + 2) / 153;
	const unsigned d = doy - (153 * mp + 2) / 5 + 1;
	const unsigned m = mp + (mp < 10 ? 3 : -9);
	*yy = (int)(y + (m <= 2));
	*mm = m;
	*dd = d;
}

static int digits(const char *s, int n, int *out)
{
	int v = 0;
	for (int i = 0; i < n; i++) {
		if (s[i] < '0' || s[i] > '9')
			return -1;
		v = v * 10 + (s[i] - '0');
	}
	*out = v;
	return 0;
}

int64_t parse_clf_time(const char *s, const char **end)
{
	int day, year, hh, mi, ss, offh, offm;
	unsigned mon = 0;

	/* 12/Mar/2024:08:00:03 +0000 */
	if (digits(s, 2, &day) || s[2] != '/')
		return -1;
	for (unsigned i = 0; i < 12; i++) {
		if (memcmp(s + 3, months[i], 3) == 0) {
			mon = i + 1;
			break;
		}
	}
	if (mon == 0 || s[6] != '/')
		return -1;
	if (digits(s + 7, 4, &year) || s[11] != ':')
		return -1;
	if (digits(s + 12, 2, &hh) || s[14] != ':' ||
	    digits(s + 15, 2, &mi) || s[17] != ':' ||
	    digits(s + 18, 2, &ss) || s[20] != ' ')
		return -1;
	if ((s[21] != '+' && s[21] != '-') ||
	    digits(s + 22, 2, &offh) || digits(s + 24, 2, &offm))
		return -1;
	if (day < 1 || day > 31 || hh > 23 || mi > 59 || ss > 60)
		return -1;

	int64_t t = days_from_civil(year, mon, (unsigned)day) * 86400 +
		    hh * 3600 + mi * 60 + ss;
	int64_t off = offh * 3600 + offm * 60;
	if (s[21] == '+')
		t -= off;
	else
		t += off;
	if (end)
		*end = s + 26;
	return t;
}

void format_utc(int64_t t, char *buf, size_t cap)
{
	int64_t days = t / 86400;
	int64_t rem = t % 86400;
	if (rem < 0) {
		rem += 86400;
		days--;
	}
	int y;
	unsigned m, d;
	civil_from_days(days, &y, &m, &d);
	snprintf(buf, cap, "%04d-%02u-%02u %02d:%02d:%02d", y, m, d,
		 (int)(rem / 3600), (int)(rem / 60 % 60), (int)(rem % 60));
}

int utc_hour(int64_t t)
{
	int64_t rem = t % 86400;
	if (rem < 0)
		rem += 86400;
	return (int)(rem / 3600);
}
