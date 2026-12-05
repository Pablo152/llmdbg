// CRC-32 as used by zlib and Ethernet (initial value and final xor 0xffffffff).
#pragma once

#include <cstddef>
#include <cstdint>

extern const uint32_t kCrc32Table[256];

uint32_t crc32(const uint8_t *data, size_t len);
