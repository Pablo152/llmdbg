/*
 * types.h - basic integer types used throughout rxqc.
 */
#ifndef RXQC_TYPES_H
#define RXQC_TYPES_H

#include <stddef.h>
#include <stdint.h>

typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
typedef unsigned long long u64;

typedef signed char s8;
typedef short s16;
typedef int s32;
typedef long long s64;

#define ARRAY_SIZE(a) (sizeof(a) / sizeof((a)[0]))

#define MIN(a, b) ((a) < (b) ? (a) : (b))
#define MAX(a, b) ((a) > (b) ? (a) : (b))

static inline u32 align8(u32 n)
{
	return (n + 7u) & ~7u;
}

#endif
