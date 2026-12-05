#ifndef LOGSTAT_TIMEUTIL_H
#define LOGSTAT_TIMEUTIL_H

#include <stddef.h>
#include <stdint.h>

/*
 * Parses the nginx $time_local format, "12/Mar/2024:08:00:03 +0000", and
 * returns seconds since the epoch in UTC.  Returns -1 if the text is not in
 * that format.  *end is set to the first character after the timestamp.
 */
int64_t parse_clf_time(const char *s, const char **end);

/* Formats t (UTC) as "2024-03-12 08:00:03". */
void format_utc(int64_t t, char *buf, size_t cap);

/* Hour of day (0-23) of t, UTC. */
int utc_hour(int64_t t);

#endif
