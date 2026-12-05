/*
 * reader.c - records of an XRB log, reassembled across pages.
 *
 * Records that fit into one page are handed out in place.  A split record
 * is copied into the pending buffer part by part; it is handed out when the
 * last part has arrived, or with partial set when a page that should have
 * continued it does not (lost or damaged page, interrupted log).  The
 * caller decides what a partial record is still good for.
 */
#include <inttypes.h>
#include <stdlib.h>
#include <string.h>

#include "reader.h"
#include "util.h"

#define REC_HDR_LEN ((u32)sizeof(struct xrb_rec_hdr))
#define PART_HDR_LEN ((u32)sizeof(struct xrb_cont_hdr))

/* Longest record we are prepared to assemble. */
#define MAX_RECORD_LEN (1u << 20)

void xrb_reader_init(struct xrb_reader *r, struct xrb_file *f)
{
	memset(r, 0, sizeof *r);
	r->f = f;
}

void xrb_reader_free(struct xrb_reader *r)
{
	free(r->pend.buf);
	r->pend.buf = NULL;
	r->pend.cap = 0;
}

static void pend_reserve(struct xrb_pending *p, u32 len)
{
	u32 cap = p->cap ? p->cap : 4096;

	if (len <= p->cap)
		return;
	while (cap < len)
		cap *= 2;
	p->buf = xrealloc(p->buf, cap);
	p->cap = cap;
}

static void pend_start(struct xrb_reader *r, u32 avail)
{
	struct xrb_pending *p = &r->pend;

	pend_reserve(p, r->rh.len);
	memcpy(p->buf, r->pl + r->pos, avail);
	p->active = 1;
	p->type = r->rh.type;
	p->flags = r->rh.flags;
	p->swapped = r->swapped;
	p->len = r->rh.len;
	p->got = avail;
	p->ref = xrb_ref(r->f, r->pos);
	p->rejects = r->f->st.rejected;
}

/* The pending record is as complete as it will get; hand it out next. */
static void finish_pending(struct xrb_reader *r, int partial)
{
	r->ready = 1;
	r->ready_partial = partial;
	if (partial) {
		r->st.partial++;
		note("%s: record at page %" PRIu64 " offset %u (%u of %u bytes) is incomplete",
		     r->f->path, (uint64_t)(r->pend.ref >> 16), (unsigned)(r->pend.ref & 0xffff),
		     r->pend.got, r->pend.len);
	} else {
		r->st.split++;
	}
}

/*
 * The current page starts with a continuation part.  Append it to the
 * pending record if it continues that record.  Returns the payload bytes
 * the part occupies; records may follow it in the same page.
 *
 * A part in the first good page after the previous part can only continue
 * the pending record.  If pages were rejected in between, one of them may
 * have held the end of the pending record and the start of another one, so
 * the part must name the pending record as its head.
 */
static u32 take_part(struct xrb_reader *r)
{
	struct xrb_pending *p = &r->pend;
	u32 n;

	if (r->used < PART_HDR_LEN) {
		r->st.bad_parts++;
		if (p->active)
			finish_pending(r, 1);
		return r->used;
	}
	memcpy(&r->part, r->pl, sizeof r->part);
	if (r->swapped)
		xrb_cont_hdr_swap(&r->part);
	n = PART_HDR_LEN + r->part.len;
	if (r->part.type != XRB_REC_CONT || n > r->used) {
		r->st.bad_parts++;
		if (p->active)
			finish_pending(r, 1);
		return r->used;
	}
	if (!p->active) {
		r->st.orphan_parts++;
		return MIN(align8(n), r->used);
	}
	if (r->f->st.rejected != p->rejects) {
		if (r->part.head != p->ref) {
			r->st.orphan_parts++;
			finish_pending(r, 1);
			return MIN(align8(n), r->used);
		}
		r->st.resumed++;
	}
	if (r->part.offset != p->got || r->part.len > p->len - p->got ||
	    r->swapped != p->swapped) {
		r->st.bad_parts++;
		finish_pending(r, 1);
		return MIN(align8(n), r->used);
	}
	memcpy(p->buf + p->got, r->pl + PART_HDR_LEN, r->part.len);
	p->got += r->part.len;
	p->rejects = r->f->st.rejected;
	if (p->got == p->len)
		finish_pending(r, 0);
	return MIN(align8(n), r->used);
}

/* Load the next page.  Returns 1, or 0 at the end, -1 on error. */
static int next_block(struct xrb_reader *r)
{
	int rc = xrb_read_block(r->f);

	r->have_block = 0;
	if (rc <= 0)
		return rc;
	r->have_block = 1;
	r->pl = xrb_payload(r->f);
	r->used = xrb_used(r->f);
	r->swapped = r->f->swapped;
	r->pos = 0;
	if (r->f->ph.flags & XRB_PF_CONT)
		r->pos = take_part(r);
	else if (r->pend.active)
		finish_pending(r, 1);
	return 1;
}

static void deliver_pending(struct xrb_reader *r, struct xrb_rec *rec)
{
	struct xrb_pending *p = &r->pend;

	rec->type = p->type;
	rec->flags = p->flags;
	rec->body = p->buf + REC_HDR_LEN;
	rec->len = p->got > REC_HDR_LEN ? p->got - REC_HDR_LEN : 0;
	rec->full_len = p->len - REC_HDR_LEN;
	rec->partial = r->ready_partial;
	rec->swapped = p->swapped;
	rec->ref = p->ref;
	p->active = 0;
	r->ready = 0;
	r->ready_partial = 0;
	r->st.records++;
}

/* The rest of the current page cannot be parsed. */
static void skip_block(struct xrb_reader *r)
{
	r->st.bad_records++;
	note("%s: page %" PRIu64 ": bad record header at offset %u", r->f->path,
	     (uint64_t)r->f->index, r->pos);
	r->pos = r->used;
}

/*
 * Hand out the next record.  rec->body stays valid until the next call.
 * Returns 1, or 0 at the end of the log, -1 on a read error.
 */
int xrb_next(struct xrb_reader *r, struct xrb_rec *rec)
{
	u32 avail;
	int rc;

	for (;;) {
		if (r->ready) {
			deliver_pending(r, rec);
			return 1;
		}
		if (!r->have_block || r->pos >= r->used) {
			rc = next_block(r);
			if (rc <= 0) {
				if (rc == 0 && r->pend.active) {
					finish_pending(r, 1);
					continue;
				}
				return rc;
			}
			continue;
		}

		avail = r->used - r->pos;
		if (avail < REC_HDR_LEN) {
			skip_block(r);
			continue;
		}
		memcpy(&r->rh, r->pl + r->pos, sizeof r->rh);
		if (r->swapped)
			xrb_rec_hdr_swap(&r->rh);
		if (r->rh.len < REC_HDR_LEN || r->rh.len > MAX_RECORD_LEN ||
		    r->rh.type == XRB_REC_CONT) {
			skip_block(r);
			continue;
		}

		if (r->rh.flags & XRB_RF_SPLIT) {
			if (r->rh.len <= avail) {
				skip_block(r);
				continue;
			}
			if (r->pend.active) {
				finish_pending(r, 1);
				continue;
			}
			pend_start(r, avail);
			r->pos = r->used;
			continue;
		}
		if (r->rh.len > avail) {
			skip_block(r);
			continue;
		}

		rec->type = r->rh.type;
		rec->flags = r->rh.flags;
		rec->body = r->pl + r->pos + REC_HDR_LEN;
		rec->len = r->rh.len - REC_HDR_LEN;
		rec->full_len = rec->len;
		rec->partial = 0;
		rec->swapped = r->swapped;
		rec->ref = xrb_ref(r->f, r->pos);
		r->pos = MIN(r->pos + align8(r->rh.len), r->used);
		r->st.records++;
		return 1;
	}
}
