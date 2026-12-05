#include "report.h"
#include "util.h"

#include <stdlib.h>
#include <string.h>

#define VERSION "2.4.1"

static void line_count(FILE *out, const char *label, unsigned long v, unsigned long whole)
{
	char b1[32], b2[16];

	if (whole)
		fprintf(out, "  %-22s %12s  %7s\n", label, fmt_count(b1, sizeof b1, v),
			fmt_pct(b2, sizeof b2, v, whole));
	else
		fprintf(out, "  %-22s %12s\n", label, fmt_count(b1, sizeof b1, v));
}

static void print_header(FILE *out, const struct cache *c, const struct run_info *ri)
{
	char b1[32], b2[32], b3[32];

	fprintf(out, "rrcache %s -- resolver cache replay\n", VERSION);
	fprintf(out, "capture    %s\n", ri->path);
	fprintf(out, "           %s records: %s client transactions, %s upstream responses,\n",
		fmt_count(b1, sizeof b1, ri->records), fmt_count(b2, sizeof b2, ri->is.clients),
		fmt_count(b3, sizeof b3, ri->is.upstream));
	fprintf(out, "           %s operator commands, %s malformed\n",
		fmt_count(b1, sizeof b1, ri->is.commands), fmt_count(b2, sizeof b2, ri->malformed));
	fprintf(out, "           %s RRsets (%s records) offered to the cache, %s records ignored\n",
		fmt_count(b1, sizeof b1, ri->is.sets), fmt_count(b2, sizeof b2, ri->is.records),
		fmt_count(b3, sizeof b3, ri->is.ignored));
	fprintf(out, "span       %s - %s\n", fmt_clock(b1, sizeof b1, ri->first_ms),
		fmt_clock(b2, sizeof b2, ri->last_ms));
	fprintf(out, "budget     %s (peak use %s)\n\n", fmt_bytes(b1, sizeof b1, c->budget),
		fmt_bytes(b2, sizeof b2, c->st.peak_used));
}

static void print_queries(FILE *out, const struct cache *c)
{
	const struct cache_stats *st = &c->st;
	char b1[32], b2[32];

	fprintf(out, "queries                  %12s\n", fmt_count(b1, sizeof b1, st->queries));
	line_count(out, "answered from cache", st->hits, st->queries);
	line_count(out, "  via CNAME chain", st->cname_hits, st->queries);
	line_count(out, "negative from cache", st->neg_hits, st->queries);
	line_count(out, "missed", st->misses, st->queries);
	if (st->chain_too_long)
		line_count(out, "CNAME chain too long", st->chain_too_long, 0);
	fprintf(out, "  additional addresses   %12s of %s target names\n\n",
		fmt_count(b1, sizeof b1, st->addl_found), fmt_count(b2, sizeof b2, st->addl_wanted));
}

static void print_answers(FILE *out, const struct cache *c)
{
	const struct cache_stats *st = &c->st;
	char b1[32], b2[32], b3[32], b4[32];

	fprintf(out, "answers                  %12s\n", fmt_count(b1, sizeof b1, st->answers));
	line_count(out, "stored", st->stored, st->answers);
	line_count(out, "  replacing a cached set", st->replaced, 0);
	line_count(out, "refused (lower rank)", st->refused, st->answers);
	line_count(out, "not cached (TTL 0)", st->ttl0, 0);
	line_count(out, "TTL capped", st->capped, 0);
	line_count(out, "rejected (CNAME loop)", st->rejected, 0);
	fprintf(out, "  stored by rank         glue %s, referral %s, answer %s, auth %s\n",
		fmt_count(b1, sizeof b1, st->rank_stored[RANK_GLUE]),
		fmt_count(b2, sizeof b2, st->rank_stored[RANK_REFERRAL]),
		fmt_count(b3, sizeof b3, st->rank_stored[RANK_ANSWER]),
		fmt_count(b4, sizeof b4, st->rank_stored[RANK_AUTH]));
	fprintf(out, "negative answers         %12s\n", fmt_count(b1, sizeof b1, st->negatives));
	line_count(out, "stored", st->neg_stored, st->negatives);
	line_count(out, "  replacing an entry", st->neg_replaced, 0);
	fprintf(out, "removed\n");
	line_count(out, "sets expired", st->expired, 0);
	line_count(out, "sets evicted", st->evicted, 0);
	fprintf(out, "  %-22s %12s\n", "  bytes evicted", fmt_bytes(b2, sizeof b2, st->evicted_bytes));
	line_count(out, "sets in conflict", st->conflicts, 0);
	line_count(out, "sets flushed", st->flushed, 0);
	line_count(out, "negative expired", st->neg_expired, 0);
	line_count(out, "negative flushed", st->neg_flushed, 0);
	line_count(out, "flush operations", st->flush_ops, 0);
	fputc('\n', out);
}

static void print_types(FILE *out, const struct cache *c)
{
	char b[5][32];

	fprintf(out, "%-8s %10s %10s %10s %10s %10s\n", "type", "queries", "hits", "negative",
		"misses", "stored");
	for (unsigned i = 0; i < TS_NSLOTS; i++) {
		const struct type_stats *t = &c->st.type[i];
		if (t->queries == 0 && t->stored == 0)
			continue;
		fprintf(out, "%-8s %10s %10s %10s %10s %10s\n", rrtype_slot_name(i),
			fmt_count(b[0], 32, t->queries), fmt_count(b[1], 32, t->hits),
			fmt_count(b[2], 32, t->neg_hits), fmt_count(b[3], 32, t->misses),
			fmt_count(b[4], 32, t->stored));
	}
	fputc('\n', out);
	fprintf(out, "stored TTLs ");
	for (unsigned i = 0; i < TTL_BUCKETS; i++)
		fprintf(out, " %8s", stats_ttl_label(i));
	fprintf(out, "\n            ");
	for (unsigned i = 0; i < TTL_BUCKETS; i++)
		fprintf(out, " %8s", fmt_count(b[0], 32, c->st.ttl_hist[i]));
	fprintf(out, "\n\n");
}

static int site_cmp(const void *pa, const void *pb)
{
	const struct site *a = *(const struct site *const *)pa;
	const struct site *b = *(const struct site *const *)pb;

	if (a->queries != b->queries)
		return a->queries > b->queries ? -1 : 1;
	return dname_canon_cmp(&a->name, &b->name);
}

static void print_sites(FILE *out, const struct cache *c, unsigned top)
{
	size_t n;
	struct site **v = sites_list(&c->sites, &n);
	char name[DNAME_TEXTMAX], b[5][32];

	qsort(v, n, sizeof *v, site_cmp);
	fprintf(out, "%-26s %8s %8s %7s %7s %6s  %s\n", "top sites by queries", "queries",
		"hit rate", "stored", "evicted", "cached", "most queried name");
	for (size_t i = 0, shown = 0; i < n && shown < top; i++) {
		const struct site *s = v[i];
		if (s == c->sites.other || s->queries == 0)
			continue;
		char hot[DNAME_TEXTMAX];
		dname_to_text(name, sizeof name, s->name.wire);
		if (s->hot.node != NULL)
			node_text(s->hot.node, hot, sizeof hot);
		else
			snprintf(hot, sizeof hot, "-");
		fprintf(out, "  %-24s %8s %8s %7s %7s %6s  %s\n", name,
			fmt_count(b[0], 32, s->queries), fmt_pct(b[1], 32, s->hits, s->queries),
			fmt_count(b[2], 32, s->stored), fmt_count(b[3], 32, s->evicted),
			fmt_count(b[4], 32, s->sets), hot);
		shown++;
	}
	free(v);
	fputc('\n', out);
}

static void print_end(FILE *out, const struct cache *c)
{
	char b1[32], b2[32], b3[16];

	fprintf(out, "cache at end\n");
	fprintf(out, "  names                  %12s\n", fmt_count(b1, sizeof b1, c->tree.count));
	fprintf(out, "  rrsets                 %12s  (%s records)\n",
		fmt_count(b1, sizeof b1, c->nsets), fmt_count(b2, sizeof b2, c->nrecs));
	fprintf(out, "  negative entries       %12s\n", fmt_count(b1, sizeof b1, c->nnegs));
	fprintf(out, "  memory in use          %12s  of %s (%s)\n", fmt_count(b1, sizeof b1, c->used),
		fmt_bytes(b2, sizeof b2, c->budget), fmt_pct(b3, sizeof b3, c->used, c->budget));
	fprintf(out, "  allocator blocks      ");
	for (int i = 0; i < MPOOL_NCLASS; i++)
		fprintf(out, " %s:%zu", c->mem.cls[i].name, c->mem.cls[i].live);
	fprintf(out, "\n\n");
}

void report_print(FILE *out, const struct cache *c, const struct run_info *ri)
{
	print_header(out, c, ri);
	print_queries(out, c);
	print_answers(out, c);
	print_types(out, c);
	print_sites(out, c, ri->top);
	print_end(out, c);
}

unsigned long report_verify(FILE *out, const struct run_info *ri)
{
	char b1[32], b2[32];

	fprintf(out, "verify: %s answers served from the cache compared with the capture, %s differ\n",
		fmt_count(b1, sizeof b1, ri->v.checked), fmt_count(b2, sizeof b2, ri->v.differ));
	for (unsigned i = 0; i < ri->v.nlisted; i++)
		fprintf(out, "verify:   %s\n", ri->v.listed[i]);
	if (ri->v.differ > ri->v.nlisted)
		fprintf(out, "verify:   ... %lu more\n", ri->v.differ - ri->v.nlisted);
	return ri->v.differ;
}
