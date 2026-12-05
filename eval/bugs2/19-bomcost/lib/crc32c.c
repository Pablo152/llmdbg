/*
 * CRC-32C over page contents, slicing-by-4.
 */
#include "pcat_int.h"

uint32_t pcat__crc32c(uint32_t crc, const void *buf, size_t len)
{
	const uint8_t *p = buf;
	const uint32_t (*t)[256] = pcat__crc32c_table;

	crc = ~crc;
	while (len > 0 && ((uintptr_t)p & 3) != 0) {
		crc = t[0][(crc ^ *p++) & 0xff] ^ (crc >> 8);
		len--;
	}
	while (len >= 4) {
		/* the tables are for little-endian word order */
		uint32_t w = (uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 |
		             (uint32_t)p[3] << 24;

		crc ^= w;
		crc = t[3][crc & 0xff] ^ t[2][(crc >> 8) & 0xff] ^ t[1][(crc >> 16) & 0xff] ^
		      t[0][crc >> 24];
		p += 4;
		len -= 4;
	}
	while (len > 0) {
		crc = t[0][(crc ^ *p++) & 0xff] ^ (crc >> 8);
		len--;
	}
	return ~crc;
}
