/* frame.c - writing and checking trace frames */
#include "frame.h"

#include <stdio.h>
#include <string.h>

#include "util.h"
#include "varint.h"

void frame_writer_init(struct frame_writer *w, struct ring *r, struct dict *d,
		       unsigned char *scratch)
{
	memset(w, 0, sizeof(*w));
	w->ring = r;
	w->dict = d;
	w->scratch = scratch;
}

static struct ring_rec *frame_start(struct frame_writer *w, unsigned type,
				    size_t len)
{
	struct ring_rec *rec = ring_reserve(w->ring, len);

	rec->type = (uint8_t)type;
	rec->aux = 0;
	rec->arg = 0;
	return rec;
}

static void frame_end(struct frame_writer *w)
{
	ring_commit(w->ring);
	w->frames++;
}

void frame_put_hello(struct frame_writer *w, unsigned source, const char *name,
		     const char *profile, unsigned nchan, unsigned nslots)
{
	struct ring_rec *rec = frame_start(w, FRAME_HELLO,
					   RING_HDR + sizeof(struct hello_body));
	struct hello_body hb;

	memset(&hb, 0, sizeof(hb));
	hb.magic = FRAME_MAGIC;
	hb.version = FRAME_VERSION;
	hb.source = (uint16_t)source;
	hb.nchan = (uint16_t)nchan;
	hb.nslots = (uint16_t)nslots;
	strlcpy_(hb.name, name, sizeof(hb.name));
	strlcpy_(hb.profile, profile, sizeof(hb.profile));
	memcpy(rec + 1, &hb, sizeof(hb));
	frame_end(w);
}

void frame_put_bind(struct frame_writer *w, unsigned slot, unsigned chan,
		    const char *name)
{
	size_t n = strlen(name);
	struct ring_rec *rec;

	if (n == 0 || n > FRAME_CHAN_NAME_MAX)
		die("frame: bad channel name '%s'", name);
	rec = frame_start(w, FRAME_BIND, RING_HDR + n);
	rec->aux = (uint8_t)slot;
	rec->arg = chan;
	memcpy(rec + 1, name, n);
	frame_end(w);
}

/* The pieces of a blob, each in its own FRAG frame. */
static void put_frags(struct frame_writer *w, uint32_t seq,
		      const unsigned char *blob, size_t total)
{
	size_t off, n;

	for (off = 0; off < total; off += n) {
		struct ring_rec *rec;
		struct frag_hdr fh;

		n = total - off < FRAG_DATA_MAX ? total - off : FRAG_DATA_MAX;
		rec = frame_start(w, FRAME_FRAG,
				  RING_HDR + sizeof(struct frag_hdr) + n);
		rec->arg = seq;
		fh.offset = (uint32_t)off;
		fh.total = (uint32_t)total;
		fh.n = (uint16_t)n;
		fh.flags = off + n == total ? FRAG_LAST : 0;
		memcpy(rec + 1, &fh, sizeof(fh));
		memcpy((unsigned char *)(rec + 1) + sizeof(fh), blob + off, n);
		frame_end(w);
		w->frags++;
	}
	w->blobs++;
}

void frame_put_event(struct frame_writer *w, unsigned slot, uint32_t seq,
		     uint32_t tdelta, int32_t value, unsigned coding,
		     const void *payload, size_t plen)
{
	unsigned char head[3 * VARINT_MAX + 1];
	const unsigned char *body = payload;
	size_t h = 0, blen = plen;
	struct ring_rec *rec;

	h += varint_put(head + h, tdelta);
	h += varint_put(head + h, zigzag_enc(value));
	head[h++] = (unsigned char)coding;
	switch (coding) {
	case PC_NONE:
		blen = 0;
		break;
	case PC_RAW:
		if (plen > FRAME_INLINE_MAX)
			die("frame: inline payload of %zu bytes", plen);
		h += varint_put(head + h, plen);
		break;
	case PC_DICT:
		if (plen > FRAME_INLINE_MAX)
			die("frame: inline payload of %zu bytes", plen);
		blen = dict_encode(w->dict, payload, plen, w->scratch);
		body = w->scratch;
		h += varint_put(head + h, blen);
		w->coded_in += plen;
		w->coded_out += blen;
		break;
	case PC_BLOB:
		if (plen == 0 || plen > BLOB_MAX)
			die("frame: blob of %zu bytes", plen);
		h += varint_put(head + h, plen);
		blen = 0;
		break;
	default:
		die("frame: unknown payload coding %u", coding);
	}
	rec = frame_start(w, FRAME_EVENT, RING_HDR + h + blen);
	rec->aux = (uint8_t)slot;
	rec->arg = seq;
	memcpy(rec + 1, head, h);
	if (blen > 0)
		memcpy((unsigned char *)(rec + 1) + h, body, blen);
	frame_end(w);
	if (coding == PC_BLOB)
		put_frags(w, seq, payload, plen);
}

void frame_put_eos(struct frame_writer *w, uint32_t events, uint64_t clock)
{
	struct ring_rec *rec = frame_start(w, FRAME_EOS,
					   RING_HDR + sizeof(struct eos_body));
	struct eos_body eb;

	rec->arg = events;
	eb.clock = clock;
	eb.blobs = w->blobs;
	memcpy(rec + 1, &eb, sizeof(eb));
	frame_end(w);
	ring_flush(w->ring);
}

const char *frame_check(const struct ring_rec *rec)
{
	switch (rec->type) {
	case FRAME_HELLO:
		if (rec->len != RING_HDR + sizeof(struct hello_body))
			return "HELLO frame has the wrong length";
		return NULL;
	case FRAME_BIND:
		if (rec->len <= RING_HDR ||
		    rec->len > RING_HDR + FRAME_CHAN_NAME_MAX)
			return "BIND frame has the wrong length";
		return NULL;
	case FRAME_EVENT:
		if (rec->len < RING_HDR + 3)
			return "EVENT frame is too short";
		return NULL;
	case FRAME_FRAG:
		if (rec->len <= RING_HDR + sizeof(struct frag_hdr) ||
		    rec->len > FRAME_MAX_REC)
			return "FRAG frame has the wrong length";
		return NULL;
	case FRAME_EOS:
		if (rec->len != RING_HDR + sizeof(struct eos_body))
			return "EOS frame has the wrong length";
		return NULL;
	default:
		return "unknown frame type";
	}
}

const char *frame_type_name(unsigned type)
{
	static const char *const names[] = {
		"?", "HELLO", "BIND", "EVENT", "FRAG", "EOS",
	};

	return type < ARRAY_LEN(names) ? names[type] : "?";
}

size_t frame_describe(const struct ring_rec *rec, char *buf, size_t cap)
{
	int n;

	switch (rec->type) {
	case FRAME_BIND:
		n = snprintf(buf, cap, "BIND slot %u -> channel %u (%.*s)",
			     rec->aux, (unsigned)rec->arg,
			     (int)frame_body_len(rec),
			     (const char *)frame_body(rec));
		break;
	case FRAME_EVENT:
		n = snprintf(buf, cap, "EVENT seq %u slot %u, %u bytes",
			     (unsigned)rec->arg, rec->aux, rec->len);
		break;
	case FRAME_FRAG: {
		struct frag_hdr fh;

		memcpy(&fh, frame_body(rec), sizeof(fh));
		n = snprintf(buf, cap, "FRAG of event %u, %u bytes at %u of %u",
			     (unsigned)rec->arg, fh.n, (unsigned)fh.offset,
			     (unsigned)fh.total);
		break;
	}
	case FRAME_EOS:
		n = snprintf(buf, cap, "EOS after %u events", (unsigned)rec->arg);
		break;
	default:
		n = snprintf(buf, cap, "%s, %u bytes", frame_type_name(rec->type),
			     rec->len);
		break;
	}
	return n < 0 ? 0 : (size_t)n;
}
