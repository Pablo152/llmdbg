/* varint.h - LEB128 variable-length integers and zigzag signed mapping */
#ifndef VARINT_H
#define VARINT_H

#include <stddef.h>
#include <stdint.h>

#define VARINT_MAX	10	/* bytes of the longest 64-bit varint */

static inline uint64_t zigzag_enc(int64_t v)
{
	return ((uint64_t)v << 1) ^ (uint64_t)(v >> 63);
}

static inline int64_t zigzag_dec(uint64_t u)
{
	return (int64_t)(u >> 1) ^ -(int64_t)(u & 1);
}

/* Bytes needed for v. */
size_t varint_len(uint64_t v);

/* Store v at p (room for varint_len(v) bytes); returns the bytes used. */
size_t varint_put(unsigned char *p, uint64_t v);

/* Read a varint from the n bytes at p into *v; returns the bytes used, or 0
 * if the varint is truncated or longer than VARINT_MAX bytes. */
size_t varint_get(const unsigned char *p, size_t n, uint64_t *v);

/* Cursor over a byte range, for reading a sequence of fields. */
struct vcur {
	const unsigned char *p;
	size_t left;
	int bad;		/* set by the first failed read */
};

void vcur_init(struct vcur *c, const void *p, size_t n);
uint64_t vcur_uint(struct vcur *c);
int64_t vcur_sint(struct vcur *c);
const unsigned char *vcur_bytes(struct vcur *c, size_t n);

#endif
