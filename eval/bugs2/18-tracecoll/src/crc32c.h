/* crc32c.h - CRC-32C (Castagnoli), as used by iSCSI, ext4 and SCTP */
#ifndef CRC32C_H
#define CRC32C_H

#include <stddef.h>
#include <stdint.h>

extern const uint32_t crc32c_tab[8][256];

/* Continue a CRC; start with crc = 0. */
uint32_t crc32c_update(uint32_t crc, const void *buf, size_t len);

static inline uint32_t crc32c(const void *buf, size_t len)
{
	return crc32c_update(0, buf, len);
}

#endif
