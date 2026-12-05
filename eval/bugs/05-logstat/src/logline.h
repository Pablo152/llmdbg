#ifndef LOGSTAT_LOGLINE_H
#define LOGSTAT_LOGLINE_H

#include <stdint.h>

enum method {
	M_GET,
	M_HEAD,
	M_POST,
	M_PUT,
	M_DELETE,
	M_PATCH,
	M_OPTIONS,
	M_OTHER,
	M_COUNT
};

/*
 * One parsed line of an nginx "combined" access log with $request_time
 * appended.  All string members point into the caller's line buffer, which
 * logline_parse() modifies in place.
 */
struct logline {
	const char *client;
	int64_t when;          /* seconds since the epoch, UTC */
	enum method method;
	char *target;          /* request target as sent, query string included */
	const char *proto;
	int status;
	uint64_t bytes;
	uint32_t ms;           /* $request_time, rounded to milliseconds */
	const char *referer;
	const char *agent;
};

/* Returns 0 on success, -1 on a malformed line (and sets *why). */
int logline_parse(char *buf, struct logline *out, const char **why);

const char *method_name(enum method m);

#endif
