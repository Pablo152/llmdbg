#ifndef LEDGER_DATE_H
#define LEDGER_DATE_H

#include <stddef.h>

/* Calendar date as found in bank exports.  A zero year marks "no date". */
struct date {
    short y;
    unsigned char m;
    unsigned char d;
};

enum date_style {
    DATE_ISO,       /* 2024-03-05 */
    DATE_DMY,       /* 05.03.2024 or 05/03/2024 */
    DATE_MDY,       /* 03/05/2024 */
    DATE_TEXT       /* 5 Mar 2024 */
};

struct date date_parse(const char *s, enum date_style style);
int date_ok(struct date d);
long date_serial(struct date d);
int date_month_key(struct date d);
int date_cmp(struct date a, struct date b);
void date_format(struct date d, char *buf, size_t n);
int month_key_parse(const char *s, int *key);
struct date month_first_day(int key);
struct date month_next(int key);
const char *month_name(int m);

#endif
