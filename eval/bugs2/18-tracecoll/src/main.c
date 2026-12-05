/* main.c - tracecoll: collect trace streams from simulated sources
 *
 * Every source runs in its own thread, generates a reproducible stream of
 * events from its seed and writes them as frames into its own ring.  One
 * collector thread drains all rings and aggregates per channel.  At the end
 * the report is printed and the collector's aggregates are checked against
 * the totals each source kept for itself.
 *
 * Exit status: 0 if every check passes, 1 if a check fails, 2 on errors.
 */
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "bell.h"
#include "catalog.h"
#include "check.h"
#include "conf.h"
#include "consumer.h"
#include "fmt.h"
#include "producer.h"
#include "report.h"
#include "util.h"

struct collector {
	struct conf conf;
	struct bell bell;
	struct source *src;
	unsigned nsrc;
	struct consumer cons;
	pthread_t cons_thread;
};

static struct collector coll;

static void usage(FILE *f)
{
	fprintf(f, "usage: %s [-q] [-v] [-n EVENTS] CONFIG\n"
		   "  -n EVENTS  events per source (overrides the file)\n"
		   "  -q         no per-channel tables\n"
		   "  -v         transport statistics\n", progname);
}

static void start(pthread_t *t, void *(*fn)(void *), void *arg, const char *name)
{
	char tname[16];
	int err = pthread_create(t, NULL, fn, arg);

	if (err != 0)
		die("cannot start thread %s: %s", name, strerror(err));
	strlcpy_(tname, name, sizeof(tname));
	pthread_setname_np(*t, tname);
}

static void join(pthread_t t)
{
	int err = pthread_join(t, NULL);

	if (err != 0)
		die("cannot join thread: %s", strerror(err));
}

static void setup(struct collector *c)
{
	unsigned i;

	bell_init(&c->bell);
	c->nsrc = c->conf.nsrc;
	c->src = xaligned(64, c->nsrc * sizeof(*c->src));
	for (i = 0; i < c->nsrc; i++) {
		const struct conf_source *cs = &c->conf.src[i];
		const struct profile *p = catalog_find(cs->profile);

		if (p == NULL)
			die("%s:%d: unknown profile %s", c->conf.path, cs->line,
			    cs->profile);
		source_init(&c->src[i], i, cs->name, p, cs->seed,
			    conf_events(&c->conf, i), c->conf.ring_size,
			    &c->bell);
	}
	consumer_init(&c->cons, c->src, c->nsrc, &c->bell);
}

static void run(struct collector *c)
{
	char name[32];
	unsigned i;

	start(&c->cons_thread, consumer_main, &c->cons, "collector");
	for (i = 0; i < c->nsrc; i++) {
		snprintf(name, sizeof(name), "src-%s", c->src[i].name);
		start(&c->src[i].thread, producer_main, &c->src[i], name);
	}
	for (i = 0; i < c->nsrc; i++)
		join(c->src[i].thread);
	join(c->cons_thread);
}

static void teardown(struct collector *c)
{
	unsigned i;

	consumer_free(&c->cons);
	for (i = 0; i < c->nsrc; i++)
		source_free(&c->src[i]);
	free(c->src);
	c->src = NULL;
	bell_destroy(&c->bell);
}

int main(int argc, char **argv)
{
	struct outbuf out;
	uint64_t events = 0;
	int quiet = 0, verbose = 0, opt;
	unsigned i, bad;

	while ((opt = getopt(argc, argv, "hn:qv")) != -1) {
		switch (opt) {
		case 'n':
			if (conf_parse_count(optarg, 0, &events) != 0 ||
			    events == 0 || events > UINT32_MAX - 1)
				die("bad event count: %s", optarg);
			break;
		case 'q':
			quiet = 1;
			break;
		case 'v':
			verbose = 1;
			break;
		case 'h':
			usage(stdout);
			return 0;
		default:
			usage(stderr);
			return 2;
		}
	}
	if (optind != argc - 1) {
		usage(stderr);
		return 2;
	}

	catalog_validate();
	conf_defaults(&coll.conf);
	conf_load(&coll.conf, argv[optind]);
	if (events != 0) {
		coll.conf.events = (uint32_t)events;
		for (i = 0; i < coll.conf.nsrc; i++)
			coll.conf.src[i].events = 0;
	}

	setup(&coll);
	run(&coll);

	out_init(&out, stdout);
	report_header(&out, &coll.conf);
	if (!quiet)
		for (i = 0; i < coll.nsrc; i++)
			report_source(&out, &coll.src[i], &coll.cons.dec[i]);
	report_totals(&out, coll.src, coll.cons.dec, coll.nsrc);
	if (verbose)
		report_transport(&out, coll.src, coll.nsrc, &coll.cons);
	out_putc(&out, '\n');
	bad = check_streams(&out, coll.src, coll.cons.dec, coll.nsrc);
	bad += check_channels(&out, coll.src, coll.cons.dec, coll.nsrc);
	out_free(&out);

	teardown(&coll);
	return bad ? 1 : 0;
}
