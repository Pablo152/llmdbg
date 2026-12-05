/*
 * xrbio.c - page layer of XRB logs.
 *
 * Pages whose magic, header or checksum is wrong, or whose payload does not
 * decode, are counted and skipped.  The receiver writes a page again when
 * programming it failed, so a rejected page is usually followed by a good
 * copy of the same data with the next page number; such numbers are not
 * counted as gaps.  The record layer notices real losses through the
 * continuation parts.
 */
#include <errno.h>
#include <inttypes.h>
#include <stdlib.h>
#include <string.h>

#include "crc32.h"
#include "inflate.h"
#include "util.h"
#include "xrbio.h"

#define CRC_OFFSET 28u

static int read_exact(FILE *fp, void *buf, size_t n, size_t *got)
{
	*got = fread(buf, 1, n, fp);
	if (*got == n)
		return 1;
	return ferror(fp) ? -1 : 0;
}

int xrb_open(struct xrb_file *f, const char *path)
{
	u8 hdr[XRB_BLOCK_HDR_LEN];
	size_t got;
	u32 hdr_len, shift;

	memset(f, 0, sizeof *f);
	f->path = xstrdup(path);
	f->fp = fopen(path, "rb");
	if (!f->fp) {
		warnx("%s: %s", path, strerror(errno));
		goto fail;
	}
	if (read_exact(f->fp, hdr, sizeof hdr, &got) <= 0) {
		warnx("%s: too short for an XRB log", path);
		goto fail;
	}
	if (get_le32(hdr) != XRB_MAGIC) {
		warnx("%s: not an XRB v2 log", path);
		goto fail;
	}
	hdr_len = get_le16(hdr + 4);
	shift = hdr[6];
	if (hdr_len != XRB_BLOCK_HDR_LEN || shift < XRB_MIN_SHIFT || shift > XRB_MAX_SHIFT) {
		warnx("%s: unsupported page layout (header %u, shift %u)", path, hdr_len, shift);
		goto fail;
	}
	f->shift = (u8)shift;
	f->blk_size = 1u << shift;
	f->file_id = get_le32(hdr + 20);
	field_str(f->station, sizeof f->station, (const char *)hdr + 16, 4);
	f->buf = xmalloc(f->blk_size);
	f->page_cap = 4 * f->blk_size;
	f->page = xmalloc(f->page_cap);

	if (fseek(f->fp, 0L, SEEK_SET) != 0) {
		warnx("%s: cannot rewind: %s", path, strerror(errno));
		goto fail;
	}
	note("%s: station %s, %u-byte pages", path, f->station, f->blk_size);
	return 0;

fail:
	xrb_close(f);
	return -1;
}

void xrb_close(struct xrb_file *f)
{
	if (f->fp)
		fclose(f->fp);
	free(f->buf);
	free(f->page);
	free(f->path);
	f->fp = NULL;
	f->buf = NULL;
	f->page = NULL;
	f->path = NULL;
}

static u32 page_crc(const struct xrb_file *f)
{
	u32 crc;

	crc = crc32_update(0, f->buf, CRC_OFFSET);
	crc = crc32_zeros(crc, sizeof f->bh.crc);
	crc = crc32_update(crc, f->buf + XRB_BLOCK_HDR_LEN, f->bh.clen);
	return crc;
}

/* Check the page in f->buf and fill f->bh.  Returns 0 if it is usable. */
static int check_block(struct xrb_file *f)
{
	if (get_le32(f->buf) != XRB_MAGIC) {
		f->st.bad_magic++;
		note("%s: page %" PRIu64 ": bad magic", f->path, (uint64_t)f->index);
		return -1;
	}
	memcpy(&f->bh, f->buf, sizeof f->bh);
	if (host_is_big_endian())
		xrb_block_hdr_swap(&f->bh);
	if (f->bh.hdr_len != XRB_BLOCK_HDR_LEN || f->bh.shift != f->shift ||
	    f->bh.file_id != f->file_id || f->bh.clen > f->blk_size - XRB_BLOCK_HDR_LEN ||
	    f->bh.ulen < XRB_PAGE_HDR_LEN || f->bh.ulen > f->page_cap ||
	    f->bh.codec > XRB_CODEC_DEFLATE) {
		f->st.bad_header++;
		note("%s: page %" PRIu64 ": inconsistent header", f->path, (uint64_t)f->index);
		return -1;
	}
	if (page_crc(f) != f->bh.crc) {
		f->st.bad_crc++;
		note("%s: page %" PRIu64 " (number %u): checksum error", f->path,
		     (uint64_t)f->index, f->bh.seq);
		return -1;
	}
	return 0;
}

/* Decode the payload of the checked page into f->page. */
static int decode_page(struct xrb_file *f)
{
	const u8 *in = f->buf + XRB_BLOCK_HDR_LEN;
	size_t got = 0;
	int rc = 0;

	if (f->bh.codec == XRB_CODEC_STORED) {
		if (f->bh.clen != f->bh.ulen)
			rc = INFLATE_ERR_DATA;
		else
			memcpy(f->page, in, f->bh.clen);
		got = f->bh.clen;
	} else {
		rc = inflate_raw(f->page, f->bh.ulen, &got, in, f->bh.clen);
	}
	if (rc == 0 && got != f->bh.ulen)
		rc = INFLATE_ERR_INPUT;
	if (rc != 0) {
		f->st.bad_payload++;
		note("%s: page %" PRIu64 ": %s", f->path, (uint64_t)f->index, inflate_error(rc));
		return -1;
	}

	memcpy(&f->ph, f->page, sizeof f->ph);
	if (host_is_big_endian())
		xrb_page_hdr_swap(&f->ph);
	if (f->ph.order > XRB_ORDER_BIG) {
		f->st.bad_payload++;
		note("%s: page %" PRIu64 ": unknown byte order %u", f->path,
		     (uint64_t)f->index, f->ph.order);
		return -1;
	}
	f->page_len = f->bh.ulen;
	f->big_endian = f->ph.order == XRB_ORDER_BIG;
	f->swapped = f->big_endian != host_is_big_endian();
	f->seen_order[f->ph.order]++;
	f->st.stored += f->bh.clen;
	f->st.decoded += f->bh.ulen;
	return 0;
}

static void check_seq(struct xrb_file *f)
{
	u32 expected = f->last_seq + 1 + (u32)f->rejected_since;

	if (f->have_seq && f->bh.seq != expected) {
		f->st.seq_gaps++;
		if (f->bh.seq > expected)
			f->st.seq_missing += f->bh.seq - expected;
		note("%s: page %" PRIu64 ": number %u, expected %u", f->path,
		     (uint64_t)f->index, f->bh.seq, expected);
	}
	f->last_seq = f->bh.seq;
	f->have_seq = 1;
	f->rejected_since = 0;
}

/*
 * Read the next usable page.  Returns 1 with the page header in f->bh and
 * the decoded payload in f->page, 0 at the end of the file, -1 on a read
 * error.
 */
int xrb_read_block(struct xrb_file *f)
{
	size_t got;
	int rc;

	for (;;) {
		rc = read_exact(f->fp, f->buf, f->blk_size, &got);
		if (rc < 0) {
			warnx("%s: read error: %s", f->path, strerror(errno));
			return -1;
		}
		if (rc == 0) {
			f->st.tail_bytes += got;
			return 0;
		}
		f->index = f->nread++;
		f->st.blocks++;
		if (check_block(f) == 0 && decode_page(f) == 0) {
			check_seq(f);
			return 1;
		}
		f->st.rejected++;
		f->rejected_since++;
	}
}
