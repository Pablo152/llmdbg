#ifndef BILLRUN_CRC32_H
#define BILLRUN_CRC32_H

#include <stddef.h>
#include <stdint.h>

/* CRC-32 as in zlib / IEEE 802.3 (reflected, polynomial 0xEDB88320). */

extern const uint32_t crc32_table[256];

uint32_t crc32_update(uint32_t crc, const void *buf, size_t len);
uint32_t crc32_of(const void *buf, size_t len);

#endif
