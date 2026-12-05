#ifndef BILLRUN_DATE_H
#define BILLRUN_DATE_H

/*
 * Dates are handled as day numbers: days since 1970-01-01 in the proleptic
 * Gregorian calendar.  A billing period [from, to) covers to - from days.
 */

#define DATE_BUFSZ 11

int date_is_leap(int y);
int date_month_days(int y, int m);
int date_valid_ymd(int y, int m, int d);
int date_from_ymd(int y, int m, int d);
void date_to_ymd(int day, int *y, int *m, int *d);
int date_parse(const char *s, int *day);
int date_parse_month(const char *s, int *y, int *m);
char *date_format(int day, char *buf);
int date_weekday(int day);
int date_month(int day);
int date_in_month(int y, int m, int d);
void date_month_step(int *y, int *m, int k);
int date_overlap(int a_from, int a_to, int b_from, int b_to);

#endif
