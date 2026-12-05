// crc32c.cpp - slice-by-8 CRC-32C.
#include "crc32c.h"

#include <cstring>

namespace kiln {

std::uint32_t crc32c(std::uint32_t crc, const void* data, std::size_t len)
{
    const unsigned char* p = static_cast<const unsigned char*>(data);
    crc = ~crc;
    while (len > 0 && (reinterpret_cast<std::uintptr_t>(p) & 7) != 0) {
        crc = (crc >> 8) ^ crc32c_table[0][(crc ^ *p++) & 0xFF];
        --len;
    }
    while (len >= 8) {
        std::uint32_t lo;
        std::uint32_t hi;
        std::memcpy(&lo, p, 4);
        std::memcpy(&hi, p + 4, 4);
        lo ^= crc;
        crc = crc32c_table[7][lo & 0xFF] ^
              crc32c_table[6][(lo >> 8) & 0xFF] ^
              crc32c_table[5][(lo >> 16) & 0xFF] ^
              crc32c_table[4][lo >> 24] ^
              crc32c_table[3][hi & 0xFF] ^
              crc32c_table[2][(hi >> 8) & 0xFF] ^
              crc32c_table[1][(hi >> 16) & 0xFF] ^
              crc32c_table[0][hi >> 24];
        p += 8;
        len -= 8;
    }
    while (len-- > 0)
        crc = (crc >> 8) ^ crc32c_table[0][(crc ^ *p++) & 0xFF];
    return ~crc;
}

} // namespace kiln
