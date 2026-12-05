// hash.h - 128-bit content hash used for file contents and action keys.
//
// The core is the xxHash64 stripe loop (four 64-bit lanes over 32-byte
// stripes); the final lane state is folded twice with different constants
// to get 128 bits.  Not a cryptographic hash.
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>

namespace kiln {

struct Hash128 {
    std::uint64_t lo = 0;
    std::uint64_t hi = 0;

    bool operator==(const Hash128& o) const { return lo == o.lo && hi == o.hi; }
    bool operator!=(const Hash128& o) const { return !(*this == o); }
    bool operator<(const Hash128& o) const { return hi != o.hi ? hi < o.hi : lo < o.lo; }
    bool zero() const { return lo == 0 && hi == 0; }
};

struct Hash128Hasher {
    std::size_t operator()(const Hash128& h) const { return static_cast<std::size_t>(h.lo ^ (h.hi >> 7)); }
};

Hash128 hash128(const void* data, std::size_t len, std::uint64_t seed = 0);

// 32 lowercase hex digits, high half first.
std::string to_hex(const Hash128& h);

// Incremental form of hash128(): update() calls may split the input
// anywhere; the result equals hash128() of the concatenation.
class Hasher {
public:
    explicit Hasher(std::uint64_t seed = 0);

    Hasher& update(const void* data, std::size_t len);
    Hasher& u8(std::uint8_t v) { return update(&v, 1); }
    Hasher& u32(std::uint32_t v);
    Hasher& u64(std::uint64_t v);
    Hasher& str(std::string_view s);   // length-prefixed
    Hasher& hash(const Hash128& h);

    Hash128 finish() const;

private:
    std::uint64_t seed_;
    std::uint64_t v_[4];
    std::uint64_t total_ = 0;
    unsigned char buf_[32];
    std::size_t buffered_ = 0;
};

// Mixes a 64-bit value; used to derive seeds.
std::uint64_t mix64(std::uint64_t x);

} // namespace kiln
