/* Order report: sums each order's days in transit. One order's date comes out wrong,
 * and the report silently counts it. Used by docs/examples/experiment.txt.
 *
 * Bug: parse_date() reads the month and the day at fixed offsets, so a date written
 * without zero padding ("2024-9-30") parses as month 9, day 0. */
#include <stdio.h>
#include <stdlib.h>

struct date {
    int year, month, day;
};

struct order {
    int id;
    const char *shipped;
    int transit_days;
};

static const struct order orders[] = {
    {1001, "2024-01-05", 3}, {1002, "2024-01-19", 2}, {1003, "2024-02-02", 4}, {1004, "2024-02-11", 1},
    {1005, "2024-02-27", 5}, {1006, "2024-03-08", 2}, {1007, "2024-03-15", 3}, {1008, "2024-03-30", 2},
    {1009, "2024-04-04", 6}, {1010, "2024-04-19", 2}, {1011, "2024-05-01", 3}, {1012, "2024-05-13", 1},
    {1013, "2024-05-28", 4}, {1014, "2024-06-06", 2}, {1015, "2024-06-21", 3}, {1016, "2024-07-02", 2},
    {1017, "2024-07-18", 5}, {1018, "2024-07-31", 2}, {1019, "2024-08-09", 3}, {1020, "2024-08-22", 4},
    {1021, "2024-09-03", 2}, {1022, "2024-09-17", 1}, {1023, "2024-9-30", 3},  {1024, "2024-10-08", 2},
    {1025, "2024-10-21", 6}, {1026, "2024-11-04", 2}, {1027, "2024-11-19", 3}, {1028, "2024-12-02", 2},
    {1029, "2024-12-16", 4}, {1030, "2024-12-30", 1},
};

struct date parse_date(const char *s) {
    struct date d;
    d.year = atoi(s);
    d.month = atoi(s + 5);
    d.day = atoi(s + 8);
    return d;
}

static int day_of_year(struct date d) {
    static const int before[] = {0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334};
    return before[d.month - 1] + d.day;
}

int main(void) {
    long total = 0;
    int n = sizeof orders / sizeof orders[0];
    for (int i = 0; i < n; i++) {
        struct date d = parse_date(orders[i].shipped);
        total += day_of_year(d) + orders[i].transit_days;
    }
    printf("%d orders, mean arrival day %.2f\n", n, (double)total / n);
    return 0;
}
