#include "caltime.h"

namespace trl {

namespace {

// Days between 1970-01-01 and 2000-01-01.
constexpr int64_t kEpochShift = 10957;

int64_t floor_div(int64_t a, int64_t b)
{
    int64_t q = a / b;
    if ((a % b != 0) && ((a < 0) != (b < 0)))
        q--;
    return q;
}

bool leap_year(int y)
{
    return (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
}

} // namespace

int64_t days_from_civil(int y, int m, int d)
{
    // Howard Hinnant's algorithm, shifted to a 2000-01-01 epoch.
    int64_t yy = y - (m <= 2 ? 1 : 0);
    int64_t era = floor_div(yy, 400);
    int64_t yoe = yy - era * 400;
    int64_t mp = (m + 9) % 12;
    int64_t doy = (153 * mp + 2) / 5 + d - 1;
    int64_t doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    return era * 146097 + doe - 719468 - kEpochShift;
}

void civil_from_days(int64_t days, int *y, int *m, int *d)
{
    int64_t z = days + kEpochShift + 719468;
    int64_t era = floor_div(z, 146097);
    int64_t doe = z - era * 146097;
    int64_t yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    int64_t doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    int64_t mp = (5 * doy + 2) / 153;
    int64_t dd = doy - (153 * mp + 2) / 5 + 1;
    int64_t mm = mp < 10 ? mp + 3 : mp - 9;
    *y = static_cast<int>(yoe + era * 400 + (mm <= 2 ? 1 : 0));
    *m = static_cast<int>(mm);
    *d = static_cast<int>(dd);
}

int days_in_month(int y, int m)
{
    static const int len[12] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};
    if (m == 2 && leap_year(y))
        return 29;
    return len[m - 1];
}

bool valid_date(int y, int m, int d)
{
    if (y < 1900 || y > 2199 || m < 1 || m > 12 || d < 1)
        return false;
    return d <= days_in_month(y, m);
}

int weekday_of_day(int64_t days)
{
    // 2000-01-01 was a Saturday (ISO 6).
    int64_t w = (days + 5) % 7;
    if (w < 0)
        w += 7;
    return static_cast<int>(w) + 1;
}

} // namespace trl
