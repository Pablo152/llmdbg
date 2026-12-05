/*
 * inflate.c - decoder for raw deflate data (RFC 1951), used for compressed
 * XRB pages.
 *
 * The decoder works on whole pages: the input and the output are complete
 * buffers, so no state is kept between calls.  Huffman codes are decoded
 * canonically from the counts of codes of each length.
 */
#include <string.h>

#include "inflate.h"

#define MAX_BITS 15		/* longest code */
#define MAX_LCODES 286		/* literal/length codes */
#define MAX_DCODES 30		/* distance codes */
#define FIX_LCODES 288

/*
 * Base values and extra bits of the length codes 257..285 and the distance
 * codes 0..29.  Generated from RFC 1951, section 3.2.5.
 */
static const u16 len_base[29] = {
	3, 4, 5, 6, 7, 8, 9, 10, 11, 13,
	15, 17, 19, 23, 27, 31, 35, 43, 51, 59,
	67, 83, 99, 115, 131, 163, 195, 227, 258,
};

static const u8 len_extra[29] = {
	0, 0, 0, 0, 0, 0, 0, 0, 1, 1,
	1, 1, 2, 2, 2, 2, 3, 3, 3, 3,
	4, 4, 4, 4, 5, 5, 5, 5, 0,
};

static const u16 dist_base[30] = {
	1, 2, 3, 4, 5, 7, 9, 13, 17, 25,
	33, 49, 65, 97, 129, 193, 257, 385, 513, 769,
	1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
};

static const u8 dist_extra[30] = {
	0, 0, 0, 0, 1, 1, 2, 2, 3, 3,
	4, 4, 5, 5, 6, 6, 7, 7, 8, 8,
	9, 9, 10, 10, 11, 11, 12, 12, 13, 13,
};

struct bits {
	const u8 *in;
	size_t inlen, pos;
	u32 buf;		/* bit buffer, next bit in bit 0 */
	int cnt;		/* bits in buf */
	u8 *out;
	size_t outlen, opos;
};

struct huffman {
	u16 count[MAX_BITS + 1];	/* codes of each length */
	u16 symbol[FIX_LCODES];		/* symbols ordered by code */
};

static int need(struct bits *s, int n, u32 *v)
{
	while (s->cnt < n) {
		if (s->pos >= s->inlen)
			return INFLATE_ERR_INPUT;
		s->buf |= (u32)s->in[s->pos++] << s->cnt;
		s->cnt += 8;
	}
	*v = s->buf & ((1u << n) - 1);
	s->buf >>= n;
	s->cnt -= n;
	return 0;
}

static int stored(struct bits *s)
{
	u32 len, nlen;

	s->buf = 0;
	s->cnt = 0;
	if (s->pos + 4 > s->inlen)
		return INFLATE_ERR_INPUT;
	len = (u32)s->in[s->pos] | (u32)s->in[s->pos + 1] << 8;
	nlen = (u32)s->in[s->pos + 2] | (u32)s->in[s->pos + 3] << 8;
	s->pos += 4;
	if (len != (~nlen & 0xffff))
		return INFLATE_ERR_DATA;
	if (s->pos + len > s->inlen)
		return INFLATE_ERR_INPUT;
	if (s->opos + len > s->outlen)
		return INFLATE_ERR_OUTPUT;
	memcpy(s->out + s->opos, s->in + s->pos, len);
	s->pos += len;
	s->opos += len;
	return 0;
}

/*
 * Build the decoding table from code lengths.  Returns 0 for a complete
 * code, > 0 for an incomplete one (allowed only for a single distance
 * code), < 0 for an over-subscribed one.
 */
static int construct(struct huffman *h, const u8 *length, int n)
{
	u16 offs[MAX_BITS + 1];
	int left, len, sym;

	memset(h->count, 0, sizeof h->count);
	for (sym = 0; sym < n; sym++)
		h->count[length[sym]]++;
	if (h->count[0] == n)
		return 0;

	left = 1;
	for (len = 1; len <= MAX_BITS; len++) {
		left <<= 1;
		left -= h->count[len];
		if (left < 0)
			return left;
	}

	offs[1] = 0;
	for (len = 1; len < MAX_BITS; len++)
		offs[len + 1] = (u16)(offs[len] + h->count[len]);
	for (sym = 0; sym < n; sym++)
		if (length[sym] != 0)
			h->symbol[offs[length[sym]]++] = (u16)sym;
	return left;
}

static int decode(struct bits *s, const struct huffman *h, int *sym)
{
	int code = 0, first = 0, index = 0, len, count;
	u32 bit;

	for (len = 1; len <= MAX_BITS; len++) {
		if (need(s, 1, &bit) < 0)
			return INFLATE_ERR_INPUT;
		code |= (int)bit;
		count = h->count[len];
		if (code - count < first) {
			*sym = h->symbol[index + (code - first)];
			return 0;
		}
		index += count;
		first += count;
		first <<= 1;
		code <<= 1;
	}
	return INFLATE_ERR_DATA;
}

static int codes(struct bits *s, const struct huffman *lencode,
		 const struct huffman *distcode)
{
	int sym, rc;
	u32 extra, len, dist;

	for (;;) {
		if ((rc = decode(s, lencode, &sym)) < 0)
			return rc;
		if (sym < 256) {
			if (s->opos >= s->outlen)
				return INFLATE_ERR_OUTPUT;
			s->out[s->opos++] = (u8)sym;
			continue;
		}
		if (sym == 256)
			return 0;

		sym -= 257;
		if (sym >= 29)
			return INFLATE_ERR_DATA;
		if ((rc = need(s, len_extra[sym], &extra)) < 0)
			return rc;
		len = len_base[sym] + extra;

		if ((rc = decode(s, distcode, &sym)) < 0)
			return rc;
		if (sym >= 30)
			return INFLATE_ERR_DATA;
		if ((rc = need(s, dist_extra[sym], &extra)) < 0)
			return rc;
		dist = dist_base[sym] + extra;
		if (dist > s->opos)
			return INFLATE_ERR_DATA;
		if (s->opos + len > s->outlen)
			return INFLATE_ERR_OUTPUT;
		while (len--) {
			s->out[s->opos] = s->out[s->opos - dist];
			s->opos++;
		}
	}
}

static int fixed(struct bits *s)
{
	struct huffman lencode, distcode;
	u8 lengths[FIX_LCODES];
	int sym;

	for (sym = 0; sym < 144; sym++)
		lengths[sym] = 8;
	for (; sym < 256; sym++)
		lengths[sym] = 9;
	for (; sym < 280; sym++)
		lengths[sym] = 7;
	for (; sym < FIX_LCODES; sym++)
		lengths[sym] = 8;
	construct(&lencode, lengths, FIX_LCODES);
	for (sym = 0; sym < MAX_DCODES; sym++)
		lengths[sym] = 5;
	construct(&distcode, lengths, MAX_DCODES);
	return codes(s, &lencode, &distcode);
}

static int dynamic(struct bits *s)
{
	static const u8 order[19] = {
		16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15
	};
	struct huffman lencode, distcode;
	u8 lengths[MAX_LCODES + MAX_DCODES];
	u32 nlen, ndist, ncode, v;
	int index, rc, sym, len;

	if (need(s, 5, &nlen) < 0 || need(s, 5, &ndist) < 0 || need(s, 4, &ncode) < 0)
		return INFLATE_ERR_INPUT;
	nlen += 257;
	ndist += 1;
	ncode += 4;
	if (nlen > MAX_LCODES || ndist > MAX_DCODES)
		return INFLATE_ERR_DATA;

	for (index = 0; index < (int)ncode; index++) {
		if (need(s, 3, &v) < 0)
			return INFLATE_ERR_INPUT;
		lengths[order[index]] = (u8)v;
	}
	for (; index < 19; index++)
		lengths[order[index]] = 0;
	if (construct(&lencode, lengths, 19) != 0)
		return INFLATE_ERR_DATA;

	index = 0;
	while (index < (int)(nlen + ndist)) {
		if ((rc = decode(s, &lencode, &sym)) < 0)
			return rc;
		if (sym < 16) {
			lengths[index++] = (u8)sym;
			continue;
		}
		len = 0;
		if (sym == 16) {
			if (index == 0)
				return INFLATE_ERR_DATA;
			len = lengths[index - 1];
			if (need(s, 2, &v) < 0)
				return INFLATE_ERR_INPUT;
			v += 3;
		} else if (sym == 17) {
			if (need(s, 3, &v) < 0)
				return INFLATE_ERR_INPUT;
			v += 3;
		} else {
			if (need(s, 7, &v) < 0)
				return INFLATE_ERR_INPUT;
			v += 11;
		}
		if (index + (int)v > (int)(nlen + ndist))
			return INFLATE_ERR_DATA;
		while (v--)
			lengths[index++] = (u8)len;
	}
	if (lengths[256] == 0)
		return INFLATE_ERR_DATA;

	rc = construct(&lencode, lengths, (int)nlen);
	if (rc < 0 || (rc > 0 && nlen - lencode.count[0] != 1))
		return INFLATE_ERR_DATA;
	rc = construct(&distcode, lengths + nlen, (int)ndist);
	if (rc < 0 || (rc > 0 && ndist - distcode.count[0] != 1))
		return INFLATE_ERR_DATA;
	return codes(s, &lencode, &distcode);
}

int inflate_raw(u8 *out, size_t outlen, size_t *produced, const u8 *in, size_t inlen)
{
	struct bits s;
	u32 last, type;
	int rc;

	memset(&s, 0, sizeof s);
	s.in = in;
	s.inlen = inlen;
	s.out = out;
	s.outlen = outlen;
	do {
		if (need(&s, 1, &last) < 0 || need(&s, 2, &type) < 0) {
			rc = INFLATE_ERR_INPUT;
			break;
		}
		if (type == 0)
			rc = stored(&s);
		else if (type == 1)
			rc = fixed(&s);
		else if (type == 2)
			rc = dynamic(&s);
		else
			rc = INFLATE_ERR_DATA;
	} while (rc == 0 && !last);
	*produced = s.opos;
	return rc;
}

const char *inflate_error(int rc)
{
	switch (rc) {
	case 0:
		return "ok";
	case INFLATE_ERR_INPUT:
		return "compressed data ends early";
	case INFLATE_ERR_OUTPUT:
		return "decoded data too long";
	case INFLATE_ERR_DATA:
		return "invalid compressed data";
	default:
		return "unknown error";
	}
}
