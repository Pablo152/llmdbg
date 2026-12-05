#ifndef RXQC_CRC32_H
#define RXQC_CRC32_H

#include "types.h"

/* Continue a CRC-32 over len bytes; start with crc = 0. */
u32 crc32_update(u32 crc, const void *buf, size_t len);
/* Same, for len zero bytes. */
u32 crc32_zeros(u32 crc, size_t len);

#endif
