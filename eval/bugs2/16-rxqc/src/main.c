/*
 * rxqc - quality check of XRB receiver logs from a network of GNSS
 * reference stations.
 *
 * Reads one log per station, checks the observations (completeness,
 * tracking interruptions, cycle slips, multipath, signal strength), the
 * receiver's own position fixes and health reports, compares the counts
 * with the receiver's session summary and prints a report.
 *
 * Exit status: 0 all logs read and all self-checks passed, 1 a self-check
 * failed or a log could not be read, 2 usage error or no usable log.
 */
#include <stdlib.h>
#include <string.h>

#include "conf.h"
#include "limits.h"
#include "report.h"
#include "station.h"
#include "util.h"

#define RXQC_VERSION "2.4.1"
#define DEFAULT_MAX_GAP_S 600

static void usage(void)
{
	fprintf(stderr,
		"usage: %s [-asv] [-c network.conf] [-g seconds] [-l lines] log.xrb...\n"
		"  -a          per-signal tables\n"
		"  -c file     network configuration: expected equipment and QC limits\n"
		"  -g seconds  longest gap counted as a tracking interruption (default %d)\n"
		"  -l lines    longest list printed per station, 0 = all (default 20)\n"
		"  -s          network summary and self-check only\n"
		"  -v          log statistics and diagnostics on stderr\n"
		"  -V          print the version\n",
		progname, DEFAULT_MAX_GAP_S);
	exit(2);
}

static long parse_num(const char *opt, const char *arg, long lo, long hi)
{
	char *end;
	long v;

	if (!arg)
		usage();
	v = strtol(arg, &end, 10);
	if (*arg == '\0' || *end != '\0' || v < lo || v > hi)
		die("%s: invalid value '%s'", opt, arg);
	return v;
}

static int cmp_station(const void *a, const void *b)
{
	const struct station *x = *(const struct station *const *)a;
	const struct station *y = *(const struct station *const *)b;
	int c = strcmp(x->code, y->code);

	return c ? c : strcmp(x->path, y->path);
}

int main(int argc, char **argv)
{
	struct report_opts ro = { 1, 0, 20 };
	u32 max_gap_s = DEFAULT_MAX_GAP_S;
	const char *conf_path = NULL;
	struct conf conf;
	struct vec findings;
	struct station **st;
	size_t nst = 0, i;
	int argi, failed = 0, status = 0;

	for (argi = 1; argi < argc && argv[argi][0] == '-' && argv[argi][1]; argi++) {
		const char *a = argv[argi];

		if (strcmp(a, "--") == 0) {
			argi++;
			break;
		}
		if (strcmp(a, "-s") == 0)
			ro.stations = 0;
		else if (strcmp(a, "-a") == 0)
			ro.signals = 1;
		else if (strcmp(a, "-c") == 0) {
			conf_path = argv[++argi];
			if (!conf_path)
				usage();
		}
		else if (strcmp(a, "-v") == 0)
			verbose = 1;
		else if (strcmp(a, "-V") == 0) {
			printf("rxqc %s\n", RXQC_VERSION);
			return 0;
		} else if (strcmp(a, "-g") == 0)
			max_gap_s = (u32)parse_num(a, argv[++argi], 1, 86400);
		else if (strcmp(a, "-l") == 0)
			ro.max_list = (int)parse_num(a, argv[++argi], 0, 100000);
		else
			usage();
	}
	if (argi >= argc)
		usage();
	conf_init(&conf);
	if (conf_path && conf_load(&conf, conf_path) < 0)
		die("%s: unusable network configuration", conf_path);

	st = xcalloc((size_t)(argc - argi), sizeof *st);
	for (; argi < argc; argi++) {
		struct station *s = xcalloc(1, sizeof *s);

		if (station_load(s, argv[argi], max_gap_s) < 0) {
			failed++;
			station_free(s);
			free(s);
			continue;
		}
		st[nst++] = s;
	}
	if (nst == 0)
		die("no usable logs");
	qsort(st, nst, sizeof *st, cmp_station);

	printf("rxqc %s  GNSS station log quality check\n\n", RXQC_VERSION);
	if (ro.stations)
		for (i = 0; i < nst; i++)
			report_station(stdout, st[i], &ro);
	report_network(stdout, st, nst, &ro);
	report_checks(stdout, st, nst, &ro);
	if (conf_path) {
		vec_init(&findings, sizeof(struct finding));
		limits_check(&conf, st, nst, &findings);
		report_findings(stdout, &conf, &findings);
		vec_free(&findings);
	}
	if (verbose) {
		fflush(stdout);
		for (i = 0; i < nst; i++)
			report_logstats(stderr, st[i]);
	}

	for (i = 0; i < nst; i++) {
		if (!st[i]->chk.done || !st[i]->chk.ok)
			status = 1;
		station_free(st[i]);
		free(st[i]);
	}
	free(st);
	conf_free(&conf);
	if (failed)
		status = 1;
	return status;
}
