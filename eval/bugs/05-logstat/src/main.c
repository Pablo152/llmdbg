/*
 * logstat: summarise nginx access logs.
 *
 *   logstat [-n TOP] [-m MIN] [-H] [-c] [-v] FILE...
 *
 *   -n TOP   rows in each table (default 10)
 *   -m MIN   minimum requests for the latency table (default 10)
 *   -H       print requests per hour
 *   -c       print the top clients
 *   -v       report malformed lines on stderr
 */
#include "reqlog.h"
#include "report.h"
#include "util.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static void usage(void)
{
	fprintf(stderr, "usage: logstat [-n TOP] [-m MIN] [-H] [-c] [-v] FILE...\n");
	exit(2);
}

static unsigned parse_count(const char *s, const char *what)
{
	char *end;
	errno = 0;
	unsigned long v = strtoul(s, &end, 10);
	if (errno || *end || v == 0 || v > 100000)
		die("bad %s: %s", what, s);
	return (unsigned)v;
}

static void load(struct reqlog *log, const char *path, int verbose)
{
	FILE *f = strcmp(path, "-") == 0 ? stdin : fopen(path, "r");
	if (!f)
		die("%s: %s", path, strerror(errno));

	char *line = NULL;
	size_t cap = 0;
	ssize_t len;
	unsigned long lineno = 0;
	while ((len = getline(&line, &cap, f)) >= 0) {
		const char *why;
		lineno++;
		if (len == 0 || line[0] == '\n' || line[0] == '#')
			continue;
		if (reqlog_add_line(log, line, &why) < 0 && verbose)
			fprintf(stderr, "%s:%lu: %s\n", path, lineno, why);
	}
	if (ferror(f))
		die("%s: read error", path);
	free(line);
	if (f != stdin)
		fclose(f);
}

int main(int argc, char **argv)
{
	struct report_opts o = {
		.title = NULL,
		.top = 10,
		.min_requests = 10,
		.show_clients = 0,
		.show_hours = 0,
	};
	int verbose = 0;
	int c;

	while ((c = getopt(argc, argv, "n:m:Hcv")) != -1) {
		switch (c) {
		case 'n':
			o.top = parse_count(optarg, "row count");
			break;
		case 'm':
			o.min_requests = parse_count(optarg, "minimum");
			break;
		case 'H':
			o.show_hours = 1;
			break;
		case 'c':
			o.show_clients = 1;
			break;
		case 'v':
			verbose = 1;
			break;
		default:
			usage();
		}
	}
	if (optind >= argc)
		usage();

	struct reqlog log;
	reqlog_init(&log);
	for (int i = optind; i < argc; i++)
		load(&log, argv[i], verbose);
	if (log.n == 0)
		die("no requests in input");

	o.title = argc - optind == 1 ? argv[optind] : "(several files)";
	report_print(stdout, &log, &o);
	reqlog_free(&log);
	return 0;
}
