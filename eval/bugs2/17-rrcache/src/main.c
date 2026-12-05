/* rrcache: replay a capture of a recursive resolver's traffic against a
 * model of its cache, to see how a given cache size would have performed,
 * check every answer the model would have served from the cache against
 * the answer the resolver actually sent, and audit the cache structures at
 * the end. */
#include "audit.h"
#include "cache.h"
#include "capture.h"
#include "ingest.h"
#include "report.h"
#include "util.h"

#include <stdio.h>
#include <string.h>

#define DEFAULT_BUDGET (160 * 1024)
#define DEFAULT_TOP 10

static void usage(void)
{
	fputs("usage: rrcache [-m BUDGET] [-n TOP] [-q] CAPTURE\n"
	      "  -m BUDGET  cache memory budget, e.g. 256K or 2M (default 160K)\n"
	      "  -n TOP     number of sites to list (default 10)\n"
	      "  -q         print only the verification and the audit\n",
	      stderr);
}

static void replay(struct cache *c, struct capture *cp, struct run_info *ri)
{
	struct crecord rec;
	char err[96];
	int first = 1, r;

	while ((r = capture_next(cp, &rec)) == 1) {
		if (first) {
			ri->first_ms = rec.ms;
			first = 0;
		}
		ri->last_ms = rec.ms;
		cache_advance(c, (uint32_t)(rec.ms / 1000));
		switch (rec.kind) {
		case CREC_CLIENT:
			r = ingest_client(c, &ri->is, &ri->v, rec.ms, rec.msg1, rec.len1, rec.msg2,
					  rec.len2, err, sizeof err);
			break;
		case CREC_UPSTREAM:
			r = ingest_upstream(c, &ri->is, rec.msg1, rec.len1, err, sizeof err);
			break;
		default:
			r = ingest_command(c, &ri->is, rec.msg1, rec.len1, err, sizeof err);
			break;
		}
		if (r < 0)
			capture_bad(cp, &rec, err);
	}
	if (r < 0)
		warnx("%s: truncated or corrupt after record %lu", cp->path, cp->records);
	ri->records = cp->records;
	ri->malformed = cp->malformed;
}

int main(int argc, char **argv)
{
	size_t budget = DEFAULT_BUDGET;
	unsigned top = DEFAULT_TOP;
	int quiet = 0;
	int i;

	for (i = 1; i < argc && argv[i][0] == '-' && argv[i][1] != '\0'; i++) {
		if (strcmp(argv[i], "-q") == 0) {
			quiet = 1;
		} else if (strcmp(argv[i], "-m") == 0 && i + 1 < argc) {
			if (parse_size(argv[++i], &budget) < 0 || budget < 4096) {
				warnx("bad budget '%s'", argv[i]);
				return 2;
			}
		} else if (strcmp(argv[i], "-n") == 0 && i + 1 < argc) {
			uint32_t v;
			if (parse_u32(argv[++i], &v) < 0 || v > 1000) {
				warnx("bad count '%s'", argv[i]);
				return 2;
			}
			top = v;
		} else {
			usage();
			return 2;
		}
	}
	if (i + 1 != argc) {
		usage();
		return 2;
	}

	struct capture cp;
	int rc = capture_open(&cp, argv[i]);
	if (rc < 0) {
		warnx(rc == -1 ? "cannot open %s" : "%s: not a version 1 capture file", argv[i]);
		return 2;
	}
	static struct cache c;
	static struct run_info ri;
	ri.path = argv[i];
	ri.top = top;
	cache_init(&c, budget, 0);
	replay(&c, &cp, &ri);
	capture_close(&cp);

	if (!quiet)
		report_print(stdout, &c, &ri);
	unsigned long differ = report_verify(stdout, &ri);
	unsigned long problems = cache_audit(&c, stdout);
	cache_destroy(&c);
	return (differ == 0 && problems == 0) ? 0 : 1;
}
