#include "report.h"
#include "logline.h"
#include "timeutil.h"
#include "util.h"

#include <stdlib.h>
#include <string.h>

struct epstat {
	uint32_t id;
	uint64_t hits;
	uint64_t bytes;
	uint64_t ms_total;
	uint32_t ms_max;
	uint32_t s4xx;
	uint32_t s5xx;
	uint32_t methods[M_COUNT];
};

struct clientstat {
	uint32_t id;
	uint64_t hits;
	uint64_t bytes;
	uint32_t errors;
};

struct totals {
	uint64_t hits;
	uint64_t bytes;
	uint64_t classes[6];      /* index status / 100; 0 unused */
	uint64_t static_hits;
	uint64_t static_bytes;
	uint64_t bot_hits;
	uint64_t hours[24];
};

static void human_bytes(uint64_t b, char *buf, size_t cap)
{
	static const char *const units[] = { "B", "kB", "MB", "GB", "TB" };
	double v = (double)b;
	unsigned u = 0;
	while (v >= 1000.0 && u < 4) {
		v /= 1000.0;
		u++;
	}
	if (u == 0)
		snprintf(buf, cap, "%llu B", (unsigned long long)b);
	else
		snprintf(buf, cap, "%.1f %s", v, units[u]);
}

static double pct(uint64_t part, uint64_t whole)
{
	return whole ? 100.0 * (double)part / (double)whole : 0.0;
}

/* qsort has no context argument, so the comparators read these. */
static const struct epstat *cmp_eps;
static const struct strtab *cmp_names;

static int by_hits(const void *a, const void *b)
{
	const struct epstat *x = &cmp_eps[*(const uint32_t *)a];
	const struct epstat *y = &cmp_eps[*(const uint32_t *)b];
	if (x->hits != y->hits)
		return x->hits > y->hits ? -1 : 1;
	return strcmp(strtab_name(cmp_names, x->id), strtab_name(cmp_names, y->id));
}

static int by_bytes(const void *a, const void *b)
{
	const struct epstat *x = &cmp_eps[*(const uint32_t *)a];
	const struct epstat *y = &cmp_eps[*(const uint32_t *)b];
	if (x->bytes != y->bytes)
		return x->bytes > y->bytes ? -1 : 1;
	return strcmp(strtab_name(cmp_names, x->id), strtab_name(cmp_names, y->id));
}

static int by_errors(const void *a, const void *b)
{
	const struct epstat *x = &cmp_eps[*(const uint32_t *)a];
	const struct epstat *y = &cmp_eps[*(const uint32_t *)b];
	if (x->s5xx != y->s5xx)
		return x->s5xx > y->s5xx ? -1 : 1;
	if (x->hits != y->hits)
		return x->hits > y->hits ? -1 : 1;
	return strcmp(strtab_name(cmp_names, x->id), strtab_name(cmp_names, y->id));
}

static int by_latency(const void *a, const void *b)
{
	const struct epstat *x = &cmp_eps[*(const uint32_t *)a];
	const struct epstat *y = &cmp_eps[*(const uint32_t *)b];
	/* compare ms_total/hits without dividing */
	unsigned __int128 l = (unsigned __int128)x->ms_total * y->hits;
	unsigned __int128 r = (unsigned __int128)y->ms_total * x->hits;
	if (l != r)
		return l > r ? -1 : 1;
	return strcmp(strtab_name(cmp_names, x->id), strtab_name(cmp_names, y->id));
}

static const struct clientstat *cmp_clients;

static int client_by_hits(const void *a, const void *b)
{
	const struct clientstat *x = &cmp_clients[*(const uint32_t *)a];
	const struct clientstat *y = &cmp_clients[*(const uint32_t *)b];
	if (x->hits != y->hits)
		return x->hits > y->hits ? -1 : 1;
	return strcmp(strtab_name(cmp_names, x->id), strtab_name(cmp_names, y->id));
}

static void accumulate(const struct reqlog *log, struct epstat *eps,
		       struct clientstat *cls, struct totals *tot)
{
	for (size_t i = 0; i < log->n; i++) {
		const struct req *r = &log->reqs[i];
		struct epstat *e = &eps[r->ep];
		struct clientstat *c = &cls[r->client];
		unsigned cls_idx = r->status / 100;

		e->hits++;
		e->bytes += r->bytes;
		e->ms_total += r->ms;
		if (r->ms > e->ms_max)
			e->ms_max = r->ms;
		if (cls_idx == 4)
			e->s4xx++;
		else if (cls_idx == 5)
			e->s5xx++;
		if (r->method < M_COUNT)
			e->methods[r->method]++;

		c->hits++;
		c->bytes += r->bytes;
		if (cls_idx >= 4)
			c->errors++;

		tot->hits++;
		tot->bytes += r->bytes;
		if (cls_idx < 6)
			tot->classes[cls_idx]++;
		if (r->flags & REQ_STATIC) {
			tot->static_hits++;
			tot->static_bytes += r->bytes;
		}
		if (r->flags & REQ_BOT)
			tot->bot_hits++;
		tot->hours[utc_hour(log->t0 + r->t)]++;
	}
}

/* The method column shows the method seen most, e.g. "GET" or "POST". */
static const char *main_method(const struct epstat *e)
{
	unsigned best = 0;
	for (unsigned m = 1; m < M_COUNT; m++)
		if (e->methods[m] > e->methods[best])
			best = m;
	return method_name((enum method)best);
}

static void print_header(FILE *out, const struct reqlog *log,
			 const struct report_opts *o, const struct totals *tot)
{
	char from[32], to[32], sent[32];
	format_utc(log->t0, from, sizeof from);
	format_utc(log->t_last, to, sizeof to);
	human_bytes(tot->bytes, sent, sizeof sent);

	fprintf(out, "logstat report: %s\n", o->title);
	fprintf(out, "  %llu requests, %zu malformed lines skipped\n",
		(unsigned long long)tot->hits, log->malformed);
	fprintf(out, "  %s .. %s UTC\n", from, to);
	fprintf(out, "  %u endpoints, %u clients, %s sent\n",
		log->endpoints.count, log->clients.count, sent);
	fprintf(out, "  static assets: %llu requests (%.1f%%), bots and probes: %llu requests (%.1f%%)\n",
		(unsigned long long)tot->static_hits, pct(tot->static_hits, tot->hits),
		(unsigned long long)tot->bot_hits, pct(tot->bot_hits, tot->hits));
}

static void print_classes(FILE *out, const struct totals *tot)
{
	fprintf(out, "\nstatus classes\n");
	for (unsigned c = 1; c < 6; c++) {
		if (!tot->classes[c])
			continue;
		fprintf(out, "  %uxx  %6llu  %5.1f%%\n", c,
			(unsigned long long)tot->classes[c],
			pct(tot->classes[c], tot->hits));
	}
}

static void print_endpoint_table(FILE *out, const char *title,
				 const struct epstat *eps, const uint32_t *order,
				 uint32_t n, const struct strtab *names,
				 const struct totals *tot)
{
	fprintf(out, "\n%s\n", title);
	fprintf(out, "  %8s %6s %10s %7s %7s  %-6s %s\n", "requests", "share",
		"bytes", "avg ms", "max ms", "method", "endpoint");
	for (uint32_t i = 0; i < n; i++) {
		const struct epstat *e = &eps[order[i]];
		fprintf(out, "  %8llu %5.1f%% %10llu %7llu %7u  %-6s %s\n",
			(unsigned long long)e->hits, pct(e->hits, tot->hits),
			(unsigned long long)e->bytes,
			(unsigned long long)(e->hits ? e->ms_total / e->hits : 0),
			e->ms_max, main_method(e), strtab_name(names, e->id));
	}
}

static void print_errors(FILE *out, const struct epstat *eps, uint32_t *order,
			 uint32_t n, unsigned top, const struct strtab *names)
{
	qsort(order, n, sizeof *order, by_errors);
	fprintf(out, "\nserver errors (5xx) by endpoint\n");
	fprintf(out, "  %6s %8s %6s  %s\n", "errors", "requests", "rate", "endpoint");
	unsigned shown = 0, rest = 0;
	uint64_t rest_errors = 0;
	for (uint32_t i = 0; i < n; i++) {
		const struct epstat *e = &eps[order[i]];
		if (!e->s5xx)
			break;
		if (shown < top) {
			fprintf(out, "  %6u %8llu %5.1f%%  %s\n", e->s5xx,
				(unsigned long long)e->hits, pct(e->s5xx, e->hits),
				strtab_name(names, e->id));
			shown++;
		} else {
			rest++;
			rest_errors += e->s5xx;
		}
	}
	if (!shown)
		fprintf(out, "  (none)\n");
	if (rest)
		fprintf(out, "  ... %llu more errors on %u other endpoints\n",
			(unsigned long long)rest_errors, rest);
}

static void print_latency(FILE *out, const struct epstat *eps, uint32_t *order,
			  uint32_t n, const struct report_opts *o,
			  const struct strtab *names)
{
	uint32_t m = 0;
	for (uint32_t i = 0; i < n; i++)
		if (eps[order[i]].hits >= o->min_requests)
			order[m++] = order[i];
	qsort(order, m, sizeof *order, by_latency);

	fprintf(out, "\nslowest endpoints (at least %u requests)\n", o->min_requests);
	fprintf(out, "  %7s %7s %8s  %s\n", "avg ms", "max ms", "requests", "endpoint");
	for (uint32_t i = 0; i < m && i < o->top; i++) {
		const struct epstat *e = &eps[order[i]];
		fprintf(out, "  %7llu %7u %8llu  %s\n",
			(unsigned long long)(e->ms_total / e->hits), e->ms_max,
			(unsigned long long)e->hits, strtab_name(names, e->id));
	}
}

static void print_hours(FILE *out, const struct totals *tot)
{
	uint64_t max = 0;
	for (int h = 0; h < 24; h++)
		if (tot->hours[h] > max)
			max = tot->hours[h];
	fprintf(out, "\nrequests per hour (UTC)\n");
	for (int h = 0; h < 24; h++) {
		if (!tot->hours[h])
			continue;
		int bar = max ? (int)(40 * tot->hours[h] / max) : 0;
		fprintf(out, "  %02d  %6llu  ", h, (unsigned long long)tot->hours[h]);
		for (int i = 0; i < bar; i++)
			fputc('#', out);
		fputc('\n', out);
	}
}

static void print_clients(FILE *out, const struct clientstat *cls, uint32_t n,
			  unsigned top, const struct strtab *names)
{
	uint32_t *order = xmalloc((size_t)n * sizeof *order);
	for (uint32_t i = 0; i < n; i++)
		order[i] = i;
	cmp_clients = cls;
	cmp_names = names;
	qsort(order, n, sizeof *order, client_by_hits);

	fprintf(out, "\ntop clients\n");
	fprintf(out, "  %8s %10s %6s  %s\n", "requests", "bytes", "errors", "client");
	for (uint32_t i = 0; i < n && i < top; i++) {
		const struct clientstat *c = &cls[order[i]];
		fprintf(out, "  %8llu %10llu %6u  %s\n", (unsigned long long)c->hits,
			(unsigned long long)c->bytes, c->errors,
			strtab_name(names, c->id));
	}
	free(order);
}

void report_print(FILE *out, const struct reqlog *log,
		  const struct report_opts *o)
{
	uint32_t nep = log->endpoints.count;
	uint32_t ncl = log->clients.count;
	struct epstat *eps = xcalloc(nep, sizeof *eps);
	struct clientstat *cls = xcalloc(ncl, sizeof *cls);
	struct totals tot;

	memset(&tot, 0, sizeof tot);
	for (uint32_t i = 0; i < nep; i++)
		eps[i].id = i;
	for (uint32_t i = 0; i < ncl; i++)
		cls[i].id = i;

	accumulate(log, eps, cls, &tot);

	print_header(out, log, o, &tot);
	print_classes(out, &tot);

	uint32_t *order = xmalloc((size_t)nep * sizeof *order);
	uint32_t n = 0;
	for (uint32_t i = 0; i < nep; i++)
		if (eps[i].hits)
			order[n++] = i;
	uint32_t shown = n < o->top ? n : o->top;

	cmp_eps = eps;
	cmp_names = &log->endpoints;

	qsort(order, n, sizeof *order, by_hits);
	print_endpoint_table(out, "top endpoints by requests", eps, order, shown,
			     &log->endpoints, &tot);

	qsort(order, n, sizeof *order, by_bytes);
	print_endpoint_table(out, "top endpoints by bytes sent", eps, order, shown,
			     &log->endpoints, &tot);

	print_errors(out, eps, order, n, o->top, &log->endpoints);
	print_latency(out, eps, order, n, o, &log->endpoints);

	if (o->show_hours)
		print_hours(out, &tot);
	if (o->show_clients)
		print_clients(out, cls, ncl, o->top, &log->clients);

	free(order);
	free(cls);
	free(eps);
}
