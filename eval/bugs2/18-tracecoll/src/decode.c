/* decode.c - the collector's view of one source's frame stream */
#include "decode.h"

#include <stdlib.h>
#include <string.h>

#include "producer.h"
#include "util.h"
#include "varint.h"

void decoder_init(struct decoder *d, const struct source *src)
{
	unsigned i;

	memset(d, 0, sizeof(*d));
	d->src = src;
	d->nchan = src->prof->nchan;
	d->agg = xcalloc(d->nchan, sizeof(*d->agg));
	for (i = 0; i < d->nchan; i++)
		agg_init(&d->agg[i]);
	for (i = 0; i < SLOT_COUNT; i++)
		d->slot_chan[i] = DEC_UNBOUND;
	d->last_slot = DEC_NO_SLOT;
	d->last_agg = NULL;
	dict_init(&d->dict);
	d->blob.buf = xmalloc(BLOB_MAX);
	d->next_seq = 1;
	window_init(&d->win);
}

void decoder_free(struct decoder *d)
{
	free(d->agg);
	free(d->blob.buf);
	d->agg = NULL;
	d->blob.buf = NULL;
}

static _Noreturn void fail(const struct decoder *d, const struct ring_rec *rec,
			   const char *why)
{
	char desc[128];

	frame_describe(rec, desc, sizeof(desc));
	die("%s: frame %llu: %s (%s)", d->src->name,
	    (unsigned long long)d->frames + 1, why, desc);
}

static void on_hello(struct decoder *d, const struct ring_rec *rec)
{
	struct hello_body hb;

	if (d->hello_seen)
		fail(d, rec, "second HELLO");
	memcpy(&hb, frame_body(rec), sizeof(hb));
	if (hb.magic != FRAME_MAGIC || hb.version != FRAME_VERSION)
		fail(d, rec, "unknown stream format");
	if (hb.source != d->src->id || hb.nchan != d->nchan ||
	    hb.nslots != SLOT_COUNT)
		fail(d, rec, "HELLO does not match the configuration");
	if (strncmp(hb.name, d->src->name, sizeof(hb.name)) != 0 ||
	    strncmp(hb.profile, d->src->prof->name, sizeof(hb.profile)) != 0)
		fail(d, rec, "HELLO names another source");
	d->hello_seen = 1;
}

static void on_bind(struct decoder *d, const struct ring_rec *rec)
{
	unsigned slot = rec->aux;
	size_t n = frame_body_len(rec);
	const char *name;

	if (slot >= SLOT_COUNT)
		fail(d, rec, "slot out of range");
	if (rec->arg >= d->nchan)
		fail(d, rec, "channel out of range");
	name = d->src->prof->chans[rec->arg].name;
	if (strlen(name) != n || memcmp(name, frame_body(rec), n) != 0)
		fail(d, rec, "channel name does not match the profile");
	d->slot_chan[slot] = (uint16_t)rec->arg;
	if (d->last_slot == slot)
		d->last_slot = DEC_NO_SLOT;
	d->binds++;
}

static struct agg_chan *slot_agg(struct decoder *d, const struct ring_rec *rec)
{
	unsigned slot = rec->aux;

	if (slot == d->last_slot)
		return d->last_agg;
	if (slot >= SLOT_COUNT)
		fail(d, rec, "slot out of range");
	if (d->slot_chan[slot] == DEC_UNBOUND)
		fail(d, rec, "event on a slot that was never bound");
	d->last_slot = slot;
	d->last_agg = &d->agg[d->slot_chan[slot]];
	return d->last_agg;
}

static void on_event(struct decoder *d, const struct ring_rec *rec)
{
	uint32_t seq = rec->arg;
	struct agg_chan *a;
	struct vcur c;
	uint64_t tdelta, n;
	int64_t value;
	const unsigned char *p, *coding;
	long len;

	if (d->blob.active)
		fail(d, rec, "EVENT while a blob is incomplete");
	if (seq != d->next_seq) {
		if (d->seq_gaps == 0)
			d->first_gap = d->next_seq;
		d->seq_gaps++;
	}
	d->next_seq = seq + 1;

	vcur_init(&c, frame_body(rec), frame_body_len(rec));
	tdelta = vcur_uint(&c);
	value = vcur_sint(&c);
	coding = vcur_bytes(&c, 1);
	if (c.bad || tdelta > UINT32_MAX || value < INT32_MIN || value > INT32_MAX)
		fail(d, rec, "bad EVENT fields");
	d->clock += tdelta;
	window_add(&d->win, d->clock);
	a = slot_agg(d, rec);
	d->events++;

	switch (*coding) {
	case PC_NONE:
		agg_add(a, d->clock, seq, (int32_t)value, NULL, 0);
		break;
	case PC_RAW:
		n = vcur_uint(&c);
		p = vcur_bytes(&c, n);
		if (c.bad || n > FRAME_INLINE_MAX)
			fail(d, rec, "bad raw payload");
		agg_add(a, d->clock, seq, (int32_t)value, p, n);
		d->payload_bytes += n;
		break;
	case PC_DICT:
		n = vcur_uint(&c);
		p = vcur_bytes(&c, n);
		if (c.bad)
			fail(d, rec, "bad coded payload");
		len = dict_decode(&d->dict, p, n, d->text, sizeof(d->text));
		if (len < 0)
			fail(d, rec, "damaged coded text");
		agg_add(a, d->clock, seq, (int32_t)value, d->text, (size_t)len);
		d->payload_bytes += (uint64_t)len;
		break;
	case PC_BLOB:
		n = vcur_uint(&c);
		if (c.bad || n == 0 || n > BLOB_MAX)
			fail(d, rec, "bad blob length");
		d->blob.active = 1;
		d->blob.seq = seq;
		d->blob.agg = a;
		d->blob.value = (int32_t)value;
		d->blob.t = d->clock;
		d->blob.total = (uint32_t)n;
		d->blob.have = 0;
		break;
	default:
		fail(d, rec, "unknown payload coding");
	}
	if (c.left != 0)
		fail(d, rec, "trailing bytes in EVENT");
}

static void on_frag(struct decoder *d, const struct ring_rec *rec)
{
	struct reasm *b = &d->blob;
	struct frag_hdr fh;
	size_t n = frame_body_len(rec) - sizeof(fh);

	if (!b->active || rec->arg != b->seq)
		fail(d, rec, "FRAG without its EVENT");
	memcpy(&fh, frame_body(rec), sizeof(fh));
	if (fh.n != n || fh.offset != b->have || fh.total != b->total ||
	    n > b->total - b->have)
		fail(d, rec, "FRAG out of order");
	memcpy(b->buf + b->have, (const unsigned char *)frame_body(rec) + sizeof(fh), n);
	b->have += (uint32_t)n;
	d->frags++;
	if (b->have < b->total) {
		if (fh.flags & FRAG_LAST)
			fail(d, rec, "blob ends early");
		return;
	}
	if (!(fh.flags & FRAG_LAST))
		fail(d, rec, "blob does not end");
	agg_add(b->agg, b->t, b->seq, b->value, b->buf, b->total);
	d->payload_bytes += b->total;
	d->blobs++;
	b->active = 0;
}

static void on_eos(struct decoder *d, const struct ring_rec *rec)
{
	struct eos_body eb;

	if (d->blob.active)
		fail(d, rec, "stream ends inside a blob");
	memcpy(&eb, frame_body(rec), sizeof(eb));
	d->eos_events = rec->arg;
	d->eos_clock = eb.clock;
	d->eos_blobs = eb.blobs;
	d->eos_seen = 1;
	window_finish(&d->win);
}

int decoder_feed(struct decoder *d, const struct ring_rec *rec)
{
	const char *why = frame_check(rec);

	if (why != NULL)
		fail(d, rec, why);
	if (d->eos_seen)
		fail(d, rec, "frame after the end of the stream");
	if (!d->hello_seen && rec->type != FRAME_HELLO)
		fail(d, rec, "stream does not start with HELLO");
	d->frames++;
	switch (rec->type) {
	case FRAME_HELLO:
		on_hello(d, rec);
		return 0;
	case FRAME_BIND:
		on_bind(d, rec);
		return 0;
	case FRAME_EVENT:
		on_event(d, rec);
		return 0;
	case FRAME_FRAG:
		on_frag(d, rec);
		return 0;
	case FRAME_EOS:
		on_eos(d, rec);
		return 1;
	default:
		fail(d, rec, "unexpected frame");
	}
}
