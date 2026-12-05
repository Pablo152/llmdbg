#include "crc32.h"

uint32_t crc32_update(uint32_t crc, const void *buf, size_t len)
{
    const unsigned char *p = buf;

    crc = ~crc;
    while (len--)
        crc = crc32_table[(crc ^ *p++) & 0xffu] ^ (crc >> 8);
    return ~crc;
}

uint32_t crc32_of(const void *buf, size_t len)
{
    return crc32_update(0, buf, len);
}
