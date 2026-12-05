/* report.c - the capture report */
#include "report.h"

#include <string.h>

#include "util.h"

void report_header(struct outbuf *o, const struct conf *c)
{
	char n1[FMT_NUM], n2[FMT_NUM];
	unsigned i;
	int same = 1;

	for (i = 1; i < c->nsrc; i++)
		if (conf_events(c, i) != conf_events(c, 0))
			same = 0;
	out_printf(o, "tracecoll: %s (%s)\n", c->title, c->path);
	if (same)
		out_printf(o, "%u sources, %s events each, %s ring per source\n",
			   c->nsrc, fmt_u64(n1, conf_events(c, 0)),
			   fmt_bytes(n2, c->ring_size));
	else
		out_printf(o, "%u sources, %s ring per source\n", c->nsrc,
			   fmt_bytes(n2, c->ring_size));
}

static void row(struct outbuf *o, unsigned namew, const char *const *cols)
{
	static const int width[] = { 0, -9, 10, 15, 10, 13, 10, 10, 11, 8, 11 };
	unsigned i;

	out_spaces(o, 2);
	out_field(o, cols[0], -(int)namew);
	for (i = 1; i < ARRAY_LEN(width); i++) {
		out_spaces(o, width[i] > 0 ? 1 : 2);
		out_field(o, cols[i], width[i]);
	}
	/* No trailing blanks. */
	while (o->len > 0 && o->buf[o->len - 1] == ' ')
		o->len--;
	out_putc(o, '\n');
}

/* The histogram knows a value only to its bucket; the bucket's upper bound
 * can lie above the largest value actually seen. */
static int64_t quantile(const struct agg_chan *a, unsigned per_mille)
{
	int64_t q = hist_quantile(&a->hist, per_mille);

	if (q > a->max)
		q = a->max;
	if (q < a->min)
		q = a->min;
	return q;
}

static void channel_row(struct outbuf *o, unsigned namew,
			const struct chan_def *def, const struct agg_chan *a)
{
	char ev[FMT_NUM], sum[FMT_NUM], mn[FMT_NUM], mean[FMT_NUM];
	char p50[FMT_NUM], p99[FMT_NUM], mx[FMT_NUM], spk[FMT_NUM];
	char pay[FMT_NUM];
	const char *cols[11];

	cols[0] = def->name;
	cols[1] = def->unit;
	cols[2] = fmt_u64(ev, a->events);
	if (a->events == 0) {
		cols[3] = "0";
		cols[4] = cols[5] = cols[6] = cols[7] = cols[8] = cols[9] = "-";
	} else {
		cols[3] = fmt_i64(sum, a->sum);
		cols[4] = fmt_i64(mn, a->min);
		cols[5] = fmt_fixed(mean, agg_mean_x100(a), 2);
		cols[6] = fmt_i64(p50, quantile(a, 500));
		cols[7] = fmt_i64(p99, quantile(a, 990));
		cols[8] = fmt_i64(mx, a->max);
		cols[9] = fmt_u64(spk, a->spikes);
	}
	cols[10] = def->pmodel == PM_NONE ? "-" : fmt_bytes(pay, a->payload_bytes);
	row(o, namew, cols);
}

void report_source(struct outbuf *o, const struct source *s,
		   const struct decoder *d)
{
	static const char *const head[] = {
		"channel", "unit", "events", "sum", "min", "mean", "p50",
		"p99", "max", "spikes", "payload",
	};
	const struct slot_cache *sc = &s->slots;
	char n1[FMT_NUM], n2[FMT_NUM], n3[FMT_NUM], n4[FMT_NUM], n5[FMT_NUM];
	char n6[FMT_NUM];
	unsigned namew = catalog_name_width(s->prof), i;

	if (namew < 7)
		namew = 7;
	out_printf(o, "\nsource %s (%s: %s), seed 0x%016llx\n", s->name,
		   s->prof->name, s->prof->desc, (unsigned long long)s->seed);
	out_printf(o, "  %s events in %s bursts over %s simulated\n",
		   fmt_u64(n1, s->gen.events), fmt_u64(n2, s->gen.bursts),
		   fmt_secs(n3, s->gen.clock));
	out_printf(o, "  %s frames, %s through the ring (%s laps), slot hit rate %s, %s binds\n",
		   fmt_u64(n1, s->ring.ws.records), fmt_bytes(n2, s->ring.ws.bytes),
		   fmt_u64(n3, ring_laps(&s->ring)),
		   fmt_pct(n4, sc->hits, sc->hits + sc->misses),
		   fmt_u64(n5, s->binds));
	out_printf(o, "  text %s coded to %s (%s words, %s from the dictionary), %s blobs in %s pieces\n",
		   fmt_bytes(n1, s->fw.coded_in), fmt_bytes(n2, s->fw.coded_out),
		   fmt_u64(n3, s->dict->refs + s->dict->news),
		   fmt_pct(n4, s->dict->refs, s->dict->refs + s->dict->news),
		   fmt_u64(n5, s->fw.blobs), fmt_u64(n6, s->fw.frags));
	if (d->win.started)
		out_printf(o, "  busiest second: %s events at %s s, %s events in the last %u s\n",
			   fmt_u64(n1, d->win.peak_count), fmt_u64(n2, d->win.peak_sec),
			   fmt_u64(n3, window_recent(&d->win, WINDOW_SECS)), WINDOW_SECS);
	row(o, namew, head);
	for (i = 0; i < s->prof->nchan; i++)
		channel_row(o, namew, &s->prof->chans[i], &d->agg[i]);
}

void report_totals(struct outbuf *o, const struct source *src,
		   const struct decoder *dec, unsigned n)
{
	char n1[FMT_NUM], n2[FMT_NUM], n3[FMT_NUM];
	uint64_t events = 0, bytes = 0, frames = 0;
	unsigned i, chans = 0;

	for (i = 0; i < n; i++) {
		events += dec[i].events;
		bytes += dec[i].payload_bytes;
		frames += src[i].ring.ws.records;
		chans += dec[i].nchan;
	}
	out_printf(o, "\ntotal: %s events on %u channels, %s payload, %s frames\n",
		   fmt_u64(n1, events), chans, fmt_bytes(n2, bytes),
		   fmt_u64(n3, frames));
}

void report_transport(struct outbuf *o, const struct source *src,
		      unsigned n, const struct consumer *c)
{
	char n1[FMT_NUM], n2[FMT_NUM], n3[FMT_NUM], n4[FMT_NUM];
	unsigned i;

	out_puts(o, "\ntransport (varies from run to run):\n");
	for (i = 0; i < n; i++) {
		const struct ring_wstats *ws = &src[i].ring.ws;

		out_printf(o, "  %-8s flushes %s, full %s times, slept %s times, releases %s\n",
			   src[i].name, fmt_u64(n1, ws->flushes),
			   fmt_u64(n2, ws->stalls), fmt_u64(n3, ws->sleeps),
			   fmt_u64(n4, src[i].ring.rs.releases));
	}
	out_printf(o, "  collector rounds %s, idle %s, slept %s times\n",
		   fmt_u64(n1, c->rounds), fmt_u64(n2, c->idle_rounds),
		   fmt_u64(n3, c->sleeps));
}
