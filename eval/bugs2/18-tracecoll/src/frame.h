/* frame.h - the trace stream carried in a ring
 *
 * Every frame is a ring record (struct ring_rec):
 *
 *   HELLO  aux 0,    arg 0,       body struct hello_body
 *   BIND   aux slot, arg channel, body the channel's name: from now on the
 *                                 slot stands for the channel
 *   EVENT  aux slot, arg seq,     body: varint tdelta, varint zigzag value,
 *                                 byte coding, then by coding:
 *            PC_NONE  nothing
 *            PC_RAW   varint n, n payload bytes
 *            PC_DICT  varint n, n bytes of dictionary-coded text (dict.h)
 *            PC_BLOB  varint total: the payload follows in FRAG frames
 *   FRAG   aux 0,    arg seq,     body struct frag_hdr, then n payload bytes
 *   EOS    aux 0,    arg events,  body struct eos_body
 *
 * Event sequence numbers start at 1 and go up by one per event.  Channels
 * are indices into the source's profile.  The FRAG frames of a blob follow
 * its EVENT directly and in order.
 */
#ifndef FRAME_H
#define FRAME_H

#include <stddef.h>
#include <stdint.h>

#include "dict.h"
#include "ring.h"

#define FRAME_HELLO	1u
#define FRAME_BIND	2u
#define FRAME_EVENT	3u
#define FRAME_FRAG	4u
#define FRAME_EOS	5u

#define PC_NONE		0u
#define PC_RAW		1u
#define PC_DICT		2u
#define PC_BLOB		3u

#define FRAME_MAGIC	0x54524332u	/* "TRC2" */
#define FRAME_VERSION	3u
#define FRAME_NAME_MAX	16
#define FRAME_CHAN_NAME_MAX 32
#define FRAME_INLINE_MAX 256		/* longest payload sent in the EVENT */
#define FRAG_DATA_MAX	1024		/* payload bytes per FRAG */
#define BLOB_MAX	(64u * 1024)

struct hello_body {
	uint32_t magic;
	uint16_t version;
	uint16_t source;
	uint16_t nchan;
	uint16_t nslots;
	char name[FRAME_NAME_MAX];
	char profile[FRAME_NAME_MAX];
};

struct frag_hdr {
	uint32_t offset;	/* of this piece within the blob */
	uint32_t total;		/* blob length */
	uint16_t n;		/* bytes in this piece */
	uint16_t flags;
};

#define FRAG_LAST	0x0001u

struct eos_body {
	uint64_t clock;		/* simulated time of the last event */
	uint64_t blobs;
};

/* Longest frame: a full FRAG. */
#define FRAME_MAX_REC	(RING_HDR + sizeof(struct frag_hdr) + FRAG_DATA_MAX)

/* The writer's side of a stream. */
struct frame_writer {
	struct ring *ring;
	struct dict *dict;
	unsigned char *scratch;		/* dict_bound(FRAME_INLINE_MAX) bytes */
	uint64_t frames;
	uint64_t blobs;
	uint64_t frags;
	uint64_t coded_in;		/* text bytes given to the dictionary */
	uint64_t coded_out;
};

void frame_writer_init(struct frame_writer *w, struct ring *r, struct dict *d,
		       unsigned char *scratch);

void frame_put_hello(struct frame_writer *w, unsigned source, const char *name,
		     const char *profile, unsigned nchan, unsigned nslots);
void frame_put_bind(struct frame_writer *w, unsigned slot, unsigned chan,
		    const char *name);
void frame_put_event(struct frame_writer *w, unsigned slot, uint32_t seq,
		     uint32_t tdelta, int32_t value, unsigned coding,
		     const void *payload, size_t plen);
void frame_put_eos(struct frame_writer *w, uint32_t events, uint64_t clock);

/* Length checks by type; NULL if fine, else what is wrong. */
const char *frame_check(const struct ring_rec *rec);
const char *frame_type_name(unsigned type);
size_t frame_describe(const struct ring_rec *rec, char *buf, size_t cap);

static inline const void *frame_body(const struct ring_rec *rec)
{
	return rec + 1;
}

static inline size_t frame_body_len(const struct ring_rec *rec)
{
	return rec->len - RING_HDR;
}

#endif
