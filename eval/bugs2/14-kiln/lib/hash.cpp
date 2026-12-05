// hash.cpp - 128-bit content hash (xxHash64 stripe loop, double fold).
#include "hash.h"

#include <cstring>

namespace kiln {

namespace {

constexpr std::uint64_t P1 = 0x9E3779B185EBCA87ULL;
constexpr std::uint64_t P2 = 0xC2B2AE3D27D4EB4FULL;
constexpr std::uint64_t P3 = 0x165667B19E3779F9ULL;
constexpr std::uint64_t P4 = 0x85EBCA77C2B2AE63ULL;
constexpr std::uint64_t P5 = 0x27D4EB2F165667C5ULL;

inline std::uint64_t rotl(std::uint64_t x, int r)
{
    return (x << r) | (x >> (64 - r));
}

inline std::uint64_t load64(const unsigned char* p)
{
    std::uint64_t v;
    std::memcpy(&v, p, sizeof v);
    return v;
}

inline std::uint32_t load32(const unsigned char* p)
{
    std::uint32_t v;
    std::memcpy(&v, p, sizeof v);
    return v;
}

inline std::uint64_t round(std::uint64_t acc, std::uint64_t input)
{
    acc += input * P2;
    acc = rotl(acc, 31);
    return acc * P1;
}

inline std::uint64_t merge(std::uint64_t acc, std::uint64_t v)
{
    acc ^= round(0, v);
    return acc * P1 + P4;
}

inline std::uint64_t avalanche(std::uint64_t h)
{
    h ^= h >> 33;
    h *= P2;
    h ^= h >> 29;
    h *= P3;
    h ^= h >> 32;
    return h;
}

void init_lanes(std::uint64_t v[4], std::uint64_t seed)
{
    v[0] = seed + P1 + P2;
    v[1] = seed + P2;
    v[2] = seed;
    v[3] = seed - P1;
}

void stripe(std::uint64_t v[4], const unsigned char* p)
{
    v[0] = round(v[0], load64(p));
    v[1] = round(v[1], load64(p + 8));
    v[2] = round(v[2], load64(p + 16));
    v[3] = round(v[3], load64(p + 24));
}

// Folds the lane state and the tail (fewer than 32 bytes) into 128 bits.
Hash128 fold(const std::uint64_t v[4], std::uint64_t seed, std::uint64_t total,
             const unsigned char* tail, std::size_t n)
{
    std::uint64_t a;
    std::uint64_t b;
    if (total >= 32) {
        a = rotl(v[0], 1) + rotl(v[1], 7) + rotl(v[2], 12) + rotl(v[3], 18);
        a = merge(a, v[0]);
        a = merge(a, v[1]);
        a = merge(a, v[2]);
        a = merge(a, v[3]);
        b = rotl(v[3], 3) + rotl(v[2], 11) + rotl(v[1], 17) + rotl(v[0], 23);
        b = merge(b, v[3] ^ P5);
        b = merge(b, v[2] ^ P4);
        b = merge(b, v[1] ^ P3);
        b = merge(b, v[0] ^ P2);
    } else {
        a = seed + P5;
        b = (seed ^ P3) + P1;
    }
    a += total;
    b += total * P4;

    std::size_t i = 0;
    for (; i + 8 <= n; i += 8) {
        std::uint64_t k = round(0, load64(tail + i));
        a ^= k;
        a = rotl(a, 27) * P1 + P4;
        b ^= rotl(k, 31) * P5;
        b = rotl(b, 29) * P2 + P3;
    }
    if (i + 4 <= n) {
        std::uint64_t k = static_cast<std::uint64_t>(load32(tail + i));
        a ^= k * P1;
        a = rotl(a, 23) * P2 + P3;
        b ^= k * P3;
        b = rotl(b, 19) * P4 + P1;
        i += 4;
    }
    for (; i < n; ++i) {
        std::uint64_t k = tail[i];
        a ^= k * P5;
        a = rotl(a, 11) * P1;
        b ^= k * P2;
        b = rotl(b, 13) * P3;
    }
    Hash128 h;
    h.lo = avalanche(a ^ rotl(b, 32));
    h.hi = avalanche(b + h.lo * P5);
    return h;
}

} // namespace

std::uint64_t mix64(std::uint64_t x)
{
    x ^= x >> 30;
    x *= 0xBF58476D1CE4E5B9ULL;
    x ^= x >> 27;
    x *= 0x94D049BB133111EBULL;
    x ^= x >> 31;
    return x;
}

Hash128 hash128(const void* data, std::size_t len, std::uint64_t seed)
{
    const unsigned char* p = static_cast<const unsigned char*>(data);
    std::uint64_t v[4];
    init_lanes(v, seed);
    std::size_t i = 0;
    for (; i + 32 <= len; i += 32)
        stripe(v, p + i);
    return fold(v, seed, len, p + i, len - i);
}

std::string to_hex(const Hash128& h)
{
    static const char digits[] = "0123456789abcdef";
    std::string s(32, '0');
    for (int i = 0; i < 16; ++i) {
        s[15 - i] = digits[(h.hi >> (4 * i)) & 0xF];
        s[31 - i] = digits[(h.lo >> (4 * i)) & 0xF];
    }
    return s;
}

Hasher::Hasher(std::uint64_t seed) : seed_(seed)
{
    init_lanes(v_, seed);
}

Hasher& Hasher::update(const void* data, std::size_t len)
{
    if (len == 0)
        return *this;
    const unsigned char* p = static_cast<const unsigned char*>(data);
    total_ += len;
    if (buffered_ > 0) {
        std::size_t take = 32 - buffered_;
        if (take > len)
            take = len;
        std::memcpy(buf_ + buffered_, p, take);
        buffered_ += take;
        p += take;
        len -= take;
        if (buffered_ < 32)
            return *this;
        stripe(v_, buf_);
        buffered_ = 0;
    }
    while (len >= 32) {
        stripe(v_, p);
        p += 32;
        len -= 32;
    }
    if (len > 0) {
        std::memcpy(buf_, p, len);
        buffered_ = len;
    }
    return *this;
}

Hasher& Hasher::u32(std::uint32_t v)
{
    unsigned char b[4];
    std::memcpy(b, &v, sizeof b);
    return update(b, sizeof b);
}

Hasher& Hasher::u64(std::uint64_t v)
{
    unsigned char b[8];
    std::memcpy(b, &v, sizeof b);
    return update(b, sizeof b);
}

Hasher& Hasher::str(std::string_view s)
{
    u32(static_cast<std::uint32_t>(s.size()));
    return update(s.data(), s.size());
}

Hasher& Hasher::hash(const Hash128& h)
{
    u64(h.lo);
    return u64(h.hi);
}

Hash128 Hasher::finish() const
{
    return fold(v_, seed_, total_, buf_, buffered_);
}

} // namespace kiln
