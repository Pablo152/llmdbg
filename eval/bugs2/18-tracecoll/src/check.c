/* check.c - compare what the collector received with what the sources sent
 *
 * Every source keeps its own per-channel totals while it generates events;
 * nothing of that travels through the ring.  At the end they must equal the
 * collector's aggregates exactly: event count, sum of values, payload bytes
 * and the sum of the payload CRCs.
 */
#include "check.h"

#include "util.h"

unsigned check_streams(struct outbuf *o, const struct source *src,
		       const struct decoder *dec, unsigned n)
{
	char n1[FMT_NUM], n2[FMT_NUM];
	unsigned i, bad = 0;
	uint64_t gaps = 0;

	for (i = 0; i < n; i++) {
		const struct decoder *d = &dec[i];
		const struct source *s = &src[i];

		gaps += d->seq_gaps;
		if (d->seq_gaps > 0) {
			out_printf(o, "check: %s: %s sequence gaps, the first before event %u\n",
				   s->name, fmt_u64(n1, d->seq_gaps), d->first_gap);
			bad++;
		}
		if (!d->eos_seen || d->eos_events != d->events ||
		    d->events != s->nevents) {
			out_printf(o, "check: %s: received %s events, end of stream says %s\n",
				   s->name, fmt_u64(n1, d->events),
				   fmt_u64(n2, d->eos_events));
			bad++;
		}
		if (d->eos_blobs != d->blobs) {
			out_printf(o, "check: %s: received %s blobs, end of stream says %s\n",
				   s->name, fmt_u64(n1, d->blobs),
				   fmt_u64(n2, d->eos_blobs));
			bad++;
		}
		if (d->eos_clock != d->clock) {
			out_printf(o, "check: %s: stream ends at %llu us, end of stream says %llu us\n",
				   s->name, (unsigned long long)d->clock,
				   (unsigned long long)d->eos_clock);
			bad++;
		}
	}
	out_printf(o, "streams: %u of %u complete, %s sequence gaps, end-of-stream totals %s\n",
		   n, n, fmt_u64(n1, gaps), bad ? "differ" : "match");
	return bad;
}

static void describe(struct outbuf *o, uint64_t events, int64_t sum,
		     uint64_t bytes, uint64_t crc)
{
	char n1[FMT_NUM], n2[FMT_NUM], n3[FMT_NUM];

	out_printf(o, "%s events, sum %s, %s payload bytes, payload crc %016llx",
		   fmt_u64(n1, events), fmt_i64(n2, sum), fmt_u64(n3, bytes),
		   (unsigned long long)crc);
}

unsigned check_channels(struct outbuf *o, const struct source *src,
			const struct decoder *dec, unsigned n)
{
	char n1[FMT_NUM];
	unsigned i, j, total = 0, bad = 0;
	uint64_t events = 0;

	for (i = 0; i < n; i++) {
		const struct source *s = &src[i];

		for (j = 0; j < s->prof->nchan; j++) {
			const struct chan_totals *t = &s->tot[j];
			const struct agg_chan *a = &dec[i].agg[j];

			total++;
			events += a->events;
			if (a->events == t->events && a->sum == t->sum &&
			    a->payload_bytes == t->payload_bytes &&
			    a->payload_crc == t->payload_crc)
				continue;
			bad++;
			out_printf(o, "self-check: %s/%s: collector ", s->name,
				   s->prof->chans[j].name);
			describe(o, a->events, a->sum, a->payload_bytes,
				 a->payload_crc);
			out_puts(o, "; source ");
			describe(o, t->events, t->sum, t->payload_bytes,
				 t->payload_crc);
			out_putc(o, '\n');
		}
	}
	if (bad == 0)
		out_printf(o, "self-check: ok (%u channels, %s events)\n", total,
			   fmt_u64(n1, events));
	else
		out_printf(o, "self-check: FAILED (%u of %u channels differ)\n",
			   bad, total);
	return bad;
}
