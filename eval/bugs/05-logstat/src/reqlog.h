#ifndef LOGSTAT_REQLOG_H
#define LOGSTAT_REQLOG_H

#include <stddef.h>
#include <stdint.h>

#include "strtab.h"

#define REQ_STATIC 0x01   /* static asset: /static/..., favicon, robots.txt */
#define REQ_BOT    0x02   /* health checks, crawlers, scripted clients */

/*
 * One request.  A day of logs from a busy site is a few million lines and
 * every report pass walks all of them, so this is kept to 16 bytes; the
 * strings live once in the endpoint and client tables.
 */
struct req {
	uint32_t t;        /* seconds since the first request in the log */
	uint32_t bytes;
	uint16_t ms;
	uint16_t status;
	uint8_t method;    /* enum method */
	uint8_t client;
	uint8_t ep;
	uint8_t flags;
};

struct reqlog {
	struct req *reqs;
	size_t n;
	size_t cap;
	int64_t t0;          /* time of the first request */
	int64_t t_last;      /* latest request time seen */
	size_t malformed;
	struct strtab endpoints;
	struct strtab clients;
};

void reqlog_init(struct reqlog *log);
void reqlog_free(struct reqlog *log);

/*
 * Parses one access-log line and appends it.  Returns 0 if the line was
 * added, -1 if it was malformed (counted in log->malformed, *why says why).
 */
int reqlog_add_line(struct reqlog *log, char *line, const char **why);

#endif
