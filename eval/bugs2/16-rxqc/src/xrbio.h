/*
 * xrbio.h - page layer of XRB logs: page checks, payload decoding, byte
 * order of the records.
 */
#ifndef RXQC_XRBIO_H
#define RXQC_XRBIO_H

#include <stdio.h>

#include "xrb.h"

struct xrb_blkstats {
	u64 blocks;		/* whole pages read */
	u64 rejected;		/* pages not used, the sum of the next four */
	u64 bad_magic;
	u64 bad_header;
	u64 bad_crc;
	u64 bad_payload;	/* payload does not decode */
	u64 seq_gaps;		/* places where page numbers jump */
	u64 seq_missing;	/* pages missing at those places */
	u64 tail_bytes;		/* bytes after the last whole page */
	u64 stored;		/* payload bytes as stored */
	u64 decoded;		/* ... and after decoding */
};

struct xrb_file {
	FILE *fp;
	char *path;
	u8 shift;
	u32 blk_size;
	char station[5];
	u32 file_id;
	u8 *buf;		/* current page as stored */
	struct xrb_block_hdr bh; /* its header in host order */
	u8 *page;		/* its decoded payload */
	u32 page_len;
	u32 page_cap;
	struct xrb_page_hdr ph;	/* page header in host order */
	int big_endian;		/* records of this page are big-endian */
	int swapped;		/* ... in the opposite of the host's order */
	int seen_order[2];	/* pages met in each byte order */
	u64 index;		/* number of the current page in the file */
	u64 nread;
	u32 last_seq;
	int have_seq;
	u64 rejected_since;	/* pages rejected since the last good one */
	struct xrb_blkstats st;
};

int xrb_open(struct xrb_file *f, const char *path);
void xrb_close(struct xrb_file *f);
int xrb_read_block(struct xrb_file *f);

/* Records of the current page */
static inline const u8 *xrb_payload(const struct xrb_file *f)
{
	return f->page + XRB_PAGE_HDR_LEN;
}

static inline u32 xrb_used(const struct xrb_file *f)
{
	return f->page_len - XRB_PAGE_HDR_LEN;
}

/* Reference of a place in the current page, as in struct xrb_cont_hdr.head */
static inline uint64_t xrb_ref(const struct xrb_file *f, u32 pos)
{
	return (uint64_t)f->bh.seq << 16 | (XRB_PAGE_HDR_LEN + pos);
}

#endif
