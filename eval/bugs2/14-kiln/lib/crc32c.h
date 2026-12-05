// crc32c.h - CRC-32C (Castagnoli), as used by iSCSI and ext4 metadata.
#pragma once

#include <cstddef>
#include <cstdint>

namespace kiln {

extern const std::uint32_t crc32c_table[8][256];

// Continues a CRC over data.  Start with crc = 0; the result of one call can
// be passed to the next to checksum data given in pieces.
std::uint32_t crc32c(std::uint32_t crc, const void* data, std::size_t len);

} // namespace kiln
