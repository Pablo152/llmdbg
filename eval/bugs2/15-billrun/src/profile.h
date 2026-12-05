#ifndef BILLRUN_PROFILE_H
#define BILLRUN_PROFILE_H

/*
 * Load profiles (profile_tab.c): how a class of customer's consumption is
 * spread over the year.  The meter data agent assigns a class to each meter;
 * estimates spread consumption over the days of a stretch by the profile.
 */
struct profile {
    int code;                   /* class letter in the meter data */
    const char *tag;
    const char *name;
    double month[12];           /* relative daily use in each month, averaging 1 */
};

#define PROFILE_NSLP 'N'        /* net system load profile, also used for unknown classes */
#define PROFILE_CLP 'C'         /* controlled load */

extern const struct profile profile_table[];
extern const int profile_count;
extern const char profile_source[];

const struct profile *profile_find(int code);
double profile_weight(const struct profile *pf, int from, int to);

#endif
