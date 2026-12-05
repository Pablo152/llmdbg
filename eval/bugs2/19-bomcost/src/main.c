/*
 * bomcost - standard cost roll-up for the plant catalogue
 *
 * Reads a catalogue file (parts, bills of materials, routings, price list,
 * work centre rates, exchange rates) and prints the unit cost of every
 * finished good, split into material, labour, machine and overhead.
 */
#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "costing.h"
#include "db.h"
#include "fx.h"
#include "levels.h"
#include "partidx.h"
#include "plan.h"
#include "report.h"
#include "rollup.h"
#include "util.h"
#include "whereused.h"
#include "workctr.h"

#define BOMCOST_VERSION "2.4"

static void usage(FILE *out)
{
	fprintf(out,
	        "usage: %s [-s] [-v] [-f FAMILY] [-C CURRENCY] [-o FILE.csv] CATALOGUE\n"
	        "       %s -w PART CATALOGUE\n"
	        "       %s -c CATALOGUE\n"
	        "\n"
	        "  -f FAMILY    cost only the finished goods of this product family (code)\n"
	        "  -s           print one summary line per family instead of every item\n"
	        "  -C CURRENCY  show amounts in this currency instead of the base currency\n"
	        "  -o FILE      also write the report as CSV to FILE\n"
	        "  -v           print counters and page cache statistics on stderr\n"
	        "  -w PART      list the finished goods that use PART, and exit\n"
	        "  -c           check the catalogue file and exit\n",
	        progname, progname, progname);
}

struct options {
	const char *path;
	const char *family;
	const char *currency;
	const char *csv;
	const char *where_used;
	int summary;
	int verbose;
	int check;
};

static const char *option_arg(int argc, char **argv, int *i, const char *what)
{
	if (++*i == argc)
		die("%s needs %s", argv[*i - 1], what);
	return argv[*i];
}

static void parse_args(int argc, char **argv, struct options *o)
{
	int i;

	memset(o, 0, sizeof *o);
	for (i = 1; i < argc && argv[i][0] == '-' && argv[i][1] != 0; i++) {
		const char *a = argv[i];

		if (strcmp(a, "--") == 0) {
			i++;
			break;
		}
		if (strcmp(a, "-h") == 0 || strcmp(a, "--help") == 0) {
			usage(stdout);
			exit(0);
		}
		if (strcmp(a, "-f") == 0)
			o->family = option_arg(argc, argv, &i, "a family code");
		else if (strcmp(a, "-C") == 0)
			o->currency = option_arg(argc, argv, &i, "a currency code");
		else if (strcmp(a, "-o") == 0)
			o->csv = option_arg(argc, argv, &i, "a file name");
		else if (strcmp(a, "-w") == 0)
			o->where_used = option_arg(argc, argv, &i, "a part number");
		else if (strcmp(a, "-s") == 0)
			o->summary = 1;
		else if (strcmp(a, "-v") == 0)
			o->verbose = 1;
		else if (strcmp(a, "-c") == 0)
			o->check = 1;
		else {
			usage(stderr);
			exit(2);
		}
	}
	if (i != argc - 1) {
		usage(stderr);
		exit(2);
	}
	o->path = argv[i];
}

static void upcase(char *dst, size_t n, const char *src)
{
	size_t i;

	for (i = 0; i + 1 < n && src[i]; i++)
		dst[i] = (char)toupper((unsigned char)src[i]);
	dst[i] = 0;
}

static void print_heading(const struct db *db, const struct pidx *ix, const struct bom_graph *g)
{
	char a[32], b[32], c[32], d[32], e[32];

	printf("bomcost %s (libpcat %s)\n", BOMCOST_VERSION, pcat_version());
	printf("catalogue  %s  \"%s\"  serial %u\n", db->path, pcat_label(db->st), (unsigned)pcat_serial(db->st));
	printf("parts      %s (%s purchased, %s made, %s kits, %s finished)\n",
	       group_digits(a, sizeof a, (long long)ix->n),
	       group_digits(b, sizeof b, (long long)pidx_count(ix, KIND_PURCHASED)),
	       group_digits(c, sizeof c, (long long)pidx_count(ix, KIND_MADE)),
	       group_digits(d, sizeof d, (long long)pidx_count(ix, KIND_KIT)),
	       group_digits(e, sizeof e, (long long)pidx_count(ix, KIND_FINISHED)));
	printf("structure  %s BOM lines, %s operations, %s price breaks, %u levels\n",
	       group_digits(a, sizeof a, (long long)db_count(db->bom)),
	       group_digits(b, sizeof b, (long long)db_count(db->oper)),
	       group_digits(c, sizeof c, (long long)db_count(db->price)), g->max_llc + 1);
}

int main(int argc, char **argv)
{
	struct options opt;
	struct db db;
	struct plan plan;
	struct wctab wc;
	struct fxtab fx;
	struct pidx ix;
	struct bom_graph graph;
	struct costctx cx;
	struct report rep;
	struct rollup_stats rs;
	char a[32], b[32], cur[CUR_LEN + 1];
	int64_t rate_e9 = 1000000000LL;
	int family = -1;
	FILE *csv = NULL;

	parse_args(argc, argv, &opt);
	db_open(&db, opt.path, DB_CACHE_PAGES);
	if (opt.check) {
		int problems = db_check(&db);

		printf("%s: %d problem%s\n", opt.path, problems, problems == 1 ? "" : "s");
		db_close(&db);
		return problems ? 1 : 0;
	}

	plan_load(&plan, &db);
	wc_load(&wc, &db);
	fx_load(&fx, &db);
	pidx_load(&ix, &db);
	if (ix.unknown_uom)
		warn("%zu parts have an unknown stock unit", ix.unknown_uom);
	graph_build(&graph, &db, &ix);

	if (opt.where_used) {
		int n = whereused_print(stdout, &graph, &ix, &plan, opt.where_used);

		if (n < 0)
			die("no part %s in the catalogue", opt.where_used);
		graph_free(&graph);
		pidx_free(&ix);
		wc_free(&wc);
		plan_free(&plan);
		db_close(&db);
		return 0;
	}
	if (opt.family) {
		family = family_by_code(&plan, opt.family);
		if (family < 0)
			die("no product family %s", opt.family);
	}
	strcpy(cur, fx.base);
	if (opt.currency) {
		upcase(cur, sizeof cur, opt.currency);
		if (fx_rate(&fx, cur, &rate_e9) != 0)
			die("no exchange rate for %s", cur);
	}
	if (opt.csv) {
		csv = fopen(opt.csv, "w");
		if (csv == NULL)
			die("cannot write %s", opt.csv);
	}

	print_heading(&db, &ix, &graph);
	db_set_pins(&db, graph_nesting(&graph));
	costctx_init(&cx, &db, &plan, &wc, &fx, &ix);
	memset(&rs, 0, sizeof rs);
	rollup_components(&cx, &db, &graph, &rs);
	costtab_count(&cx.memo);
	printf("rolled up  %s made parts, %s purchased parts priced, base currency %s\n",
	       group_digits(a, sizeof a, (long long)rs.made),
	       group_digits(b, sizeof b, (long long)(cx.memo.by_source[1] + cx.memo.by_source[2])), fx.base);
	if (rs.made_failed)
		printf("           %zu made parts could not be costed\n", rs.made_failed);

	report_init(&rep, &plan, opt.summary);
	report_set_currency(&rep, cur, rate_e9);
	rollup_finished(&cx, &db, family, &rep, &rs);
	report_print(&rep, stdout);
	if (rs.obsolete)
		printf("%zu obsolete finished goods not costed\n", rs.obsolete);
	if (csv != NULL) {
		if (report_write_csv(&rep, csv) != 0 || fclose(csv) != 0)
			die("error writing %s", opt.csv);
	}

	if (opt.verbose) {
		costtab_count(&cx.memo);
		fprintf(stderr, "%s: %zu components in the cost table (%zu rolled up, %zu priced, %zu at standard)\n",
		        progname, cx.memo.used, cx.memo.by_source[0], cx.memo.by_source[1], cx.memo.by_source[2]);
		fprintf(stderr, "%s: %llu BOM lines (%llu from kits), %llu operations costed\n", progname,
		        cx.lines, cx.kit_lines, cx.operations);
		fprintf(stderr, "%s: %zu finished goods in the catalogue, %zu obsolete, %zu not selected\n",
		        progname, rs.finished, rs.obsolete, rs.filtered);
		fprintf(stderr, "%s: piece masses read for %zu parts\n", progname, ix.mass_reads);
		db_print_stats(&db);
	}

	report_free(&rep);
	costctx_free(&cx);
	graph_free(&graph);
	pidx_free(&ix);
	wc_free(&wc);
	plan_free(&plan);
	db_close(&db);
	return rs.incomplete || rs.made_failed ? 1 : 0;
}
