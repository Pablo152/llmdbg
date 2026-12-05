#include "reqlog.h"
#include "logline.h"
#include "normalize.h"
#include "util.h"

#include <stdlib.h>
#include <string.h>

void reqlog_init(struct reqlog *log)
{
	memset(log, 0, sizeof *log);
	strtab_init(&log->endpoints);
	strtab_init(&log->clients);
	log->t0 = -1;
}

void reqlog_free(struct reqlog *log)
{
	free(log->reqs);
	strtab_free(&log->endpoints);
	strtab_free(&log->clients);
	memset(log, 0, sizeof *log);
}

static int is_static(const char *ep)
{
	return strncmp(ep, "/static/", 8) == 0 ||
	       strcmp(ep, "/favicon.ico") == 0 ||
	       strcmp(ep, "/robots.txt") == 0;
}

static int is_bot(const char *agent)
{
	static const char *const marks[] = {
		"bot", "Bot", "crawler", "spider", "probe", "curl/", "Wget/",
	};
	for (size_t i = 0; i < sizeof marks / sizeof marks[0]; i++)
		if (strstr(agent, marks[i]))
			return 1;
	return 0;
}

static struct req *append(struct reqlog *log)
{
	if (log->n == log->cap) {
		log->cap = log->cap ? log->cap * 2 : 1024;
		log->reqs = xrealloc(log->reqs, log->cap * sizeof *log->reqs);
	}
	return &log->reqs[log->n++];
}

int reqlog_add_line(struct reqlog *log, char *line, const char **why)
{
	struct logline ll;
	char ep[1024];

	if (logline_parse(line, &ll, why) < 0) {
		log->malformed++;
		return -1;
	}
	if (log->t0 < 0)
		log->t0 = ll.when;
	if (ll.when < log->t0) {
		*why = "timestamp earlier than the first line";
		log->malformed++;
		return -1;
	}
	if (ll.when > log->t_last)
		log->t_last = ll.when;

	normalize_target(ll.target, ep, sizeof ep);
	uint32_t ep_id = strtab_intern(&log->endpoints, ep);
	uint32_t client_id = strtab_intern(&log->clients, ll.client);

	uint8_t flags = 0;
	if (is_static(ep))
		flags |= REQ_STATIC;
	if (is_bot(ll.agent))
		flags |= REQ_BOT;

	struct req *r = append(log);
	r->t = (uint32_t)(ll.when - log->t0);
	r->bytes = ll.bytes > UINT32_MAX ? UINT32_MAX : (uint32_t)ll.bytes;
	r->ms = ll.ms > UINT16_MAX ? UINT16_MAX : (uint16_t)ll.ms;
	r->status = (uint16_t)ll.status;
	r->method = (uint8_t)ll.method;
	r->client = client_id;
	r->ep = ep_id;
	r->flags = flags;
	return 0;
}
