#pragma once

#include <cstddef>
#include <cstdint>

extern const uint32_t kCrc32Table[256];

inline uint32_t crc32_update(uint32_t crc, const void* data, size_t n)
{
    const unsigned char* p = static_cast<const unsigned char*>(data);
    crc = ~crc;
    for (size_t i = 0; i < n; i++)
        crc = kCrc32Table[(crc ^ p[i]) & 0xff] ^ (crc >> 8);
    return ~crc;
}
