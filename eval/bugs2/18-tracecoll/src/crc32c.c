/* crc32c.c - CRC-32C, slicing-by-8 (Intel, "A Systematic Approach to
 * Building High Performance Software-Based CRC Generators", 2005)
 *
 * Little-endian only; the tables are in crc32c_tab.c.
 */
#include "crc32c.h"

#include <string.h>

uint32_t crc32c_update(uint32_t crc, const void *buf, size_t len)
{
	const unsigned char *p = buf;

	crc = ~crc;
	/* Bytes up to the first 8-byte boundary. */
	while (len > 0 && ((uintptr_t)p & 7) != 0) {
		crc = crc32c_tab[0][(crc ^ *p++) & 0xff] ^ (crc >> 8);
		len--;
	}
	while (len >= 8) {
		uint32_t lo, hi;

		memcpy(&lo, p, 4);
		memcpy(&hi, p + 4, 4);
		lo ^= crc;
		crc = crc32c_tab[7][lo & 0xff] ^
		      crc32c_tab[6][(lo >> 8) & 0xff] ^
		      crc32c_tab[5][(lo >> 16) & 0xff] ^
		      crc32c_tab[4][lo >> 24] ^
		      crc32c_tab[3][hi & 0xff] ^
		      crc32c_tab[2][(hi >> 8) & 0xff] ^
		      crc32c_tab[1][(hi >> 16) & 0xff] ^
		      crc32c_tab[0][hi >> 24];
		p += 8;
		len -= 8;
	}
	while (len > 0) {
		crc = crc32c_tab[0][(crc ^ *p++) & 0xff] ^ (crc >> 8);
		len--;
	}
	return ~crc;
}
