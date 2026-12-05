/*
 * bswap.h - byte-order helpers.
 *
 * XRB logs are written in the byte order of the receiver that produced
 * them.  Readers either convert whole structures in place (the generated
 * xrb_*_swap() functions in xrb.h use swap16/32/64 and swapf32/64 for
 * that) or pick single values out of a buffer with the get_* functions.
 */
#ifndef RXQC_BSWAP_H
#define RXQC_BSWAP_H

#include <string.h>

#include "types.h"

static inline u16 bswap16(u16 v)
{
	return (u16)(v << 8 | v >> 8);
}

static inline u32 bswap32(u32 v)
{
	return (v << 24) | ((v << 8) & 0x00ff0000u) |
	       ((v >> 8) & 0x0000ff00u) | (v >> 24);
}

static inline u64 bswap64(u64 v)
{
	return (u64)bswap32((u32)v) << 32 | bswap32((u32)(v >> 32));
}

/* In-place conversion of one field. */
static inline void swap16(void *p)
{
	u16 *q = p;
	*q = bswap16(*q);
}

static inline void swap32(void *p)
{
	u32 *q = p;
	*q = bswap32(*q);
}

static inline void swap64(void *p)
{
	u64 *q = p;
	*q = bswap64(*q);
}

static inline void swapf32(void *p)
{
	u32 v;

	memcpy(&v, p, sizeof v);
	v = bswap32(v);
	memcpy(p, &v, sizeof v);
}

static inline void swapf64(void *p)
{
	u64 v;

	memcpy(&v, p, sizeof v);
	v = bswap64(v);
	memcpy(p, &v, sizeof v);
}

/* Unaligned loads in a given byte order. */
static inline u16 get_le16(const void *p)
{
	const u8 *b = p;

	return (u16)(b[0] | b[1] << 8);
}

static inline u32 get_le32(const void *p)
{
	const u8 *b = p;

	return (u32)b[0] | (u32)b[1] << 8 | (u32)b[2] << 16 | (u32)b[3] << 24;
}

static inline u16 get_be16(const void *p)
{
	const u8 *b = p;

	return (u16)(b[0] << 8 | b[1]);
}

static inline u32 get_be32(const void *p)
{
	const u8 *b = p;

	return (u32)b[0] << 24 | (u32)b[1] << 16 | (u32)b[2] << 8 | (u32)b[3];
}

static inline u16 get_u16(const void *p, int big)
{
	return big ? get_be16(p) : get_le16(p);
}

static inline u32 get_u32(const void *p, int big)
{
	return big ? get_be32(p) : get_le32(p);
}

static inline int host_is_big_endian(void)
{
	const union {
		u32 word;
		u8 byte[4];
	} probe = { 0x01020304u };

	return probe.byte[0] == 0x01;
}

#endif
