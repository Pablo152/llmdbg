/*
 * reader.h - records of an XRB log, reassembled across pages.
 */
#ifndef RXQC_READER_H
#define RXQC_READER_H

#include "xrbio.h"

struct xrb_rec {
	u16 type;
	u16 flags;
	const u8 *body;		/* record body, after the record header */
	u32 len;		/* body bytes available */
	u32 full_len;		/* body bytes of the complete record */
	int partial;		/* len < full_len: a continuation was lost */
	int swapped;		/* body is in the opposite byte order */
	uint64_t ref;		/* page number << 16 | offset of the record header */
};

struct xrb_rdstats {
	u64 records;
	u64 split;		/* records reassembled from several parts */
	u64 partial;		/* records delivered without all their parts */
	u64 orphan_parts;	/* continuation parts that fit no record */
	u64 resumed;		/* records continued after rejected pages */
	u64 bad_parts;
	u64 bad_records;	/* unusable record headers */
	u64 unknown;		/* records of unknown type */
};

struct xrb_pending {
	int active;
	u16 type;
	u16 flags;
	int swapped;
	u32 len;		/* record length, header included */
	u32 got;		/* bytes assembled so far */
	uint64_t ref;		/* where the record header is, as in xrb_cont_hdr.head */
	u64 rejects;		/* rejected pages when the last part was taken */
	u8 *buf;
	u32 cap;
};

struct xrb_reader {
	struct xrb_file *f;
	const u8 *pl;		/* records of the current page */
	u32 used;		/* bytes in use */
	u32 pos;		/* next record */
	int swapped;		/* records of the page are in the opposite byte order */
	int have_block;
	int ready;		/* pend holds a record to hand out */
	int ready_partial;
	struct xrb_rec_hdr rh;	/* header of the current record */
	struct xrb_cont_hdr part; /* header of the current continuation part */
	struct xrb_pending pend;
	struct xrb_rdstats st;
};

void xrb_reader_init(struct xrb_reader *r, struct xrb_file *f);
void xrb_reader_free(struct xrb_reader *r);
int xrb_next(struct xrb_reader *r, struct xrb_rec *rec);

#endif
