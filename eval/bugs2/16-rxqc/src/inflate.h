/*
 * inflate.h - decoder for raw deflate data (RFC 1951).
 */
#ifndef RXQC_INFLATE_H
#define RXQC_INFLATE_H

#include "types.h"

#define INFLATE_ERR_INPUT (-1)	/* input ends before the last block */
#define INFLATE_ERR_OUTPUT (-2)	/* output would exceed outlen */
#define INFLATE_ERR_DATA (-3)	/* invalid code, length or distance */

/*
 * Decode the raw deflate stream in[0..inlen) into out[0..outlen).  Sets
 * *produced to the bytes written.  Returns 0 or a negative error.
 */
int inflate_raw(u8 *out, size_t outlen, size_t *produced, const u8 *in, size_t inlen);
const char *inflate_error(int rc);

#endif
