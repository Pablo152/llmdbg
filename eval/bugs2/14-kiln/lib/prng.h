// prng.h - deterministic pseudo-random streams (splitmix64, xoshiro256**).
//
// Used to synthesise file contents from a seed, so that a project can be
// described by sizes and seeds instead of real files.
#pragma once

#include <cstddef>
#include <cstdint>
#include <cstring>

namespace kiln {

class SplitMix64 {
public:
    explicit SplitMix64(std::uint64_t seed) : state_(seed) {}

    std::uint64_t next()
    {
        std::uint64_t z = (state_ += 0x9E3779B97F4A7C15ULL);
        z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ULL;
        z = (z ^ (z >> 27)) * 0x94D049BB133111EBULL;
        return z ^ (z >> 31);
    }

private:
    std::uint64_t state_;
};

class Xoshiro256 {
public:
    explicit Xoshiro256(std::uint64_t seed)
    {
        SplitMix64 sm(seed);
        for (auto& w : s_)
            w = sm.next();
    }

    std::uint64_t next()
    {
        const std::uint64_t result = rotl(s_[1] * 5, 7) * 9;
        const std::uint64_t t = s_[1] << 17;
        s_[2] ^= s_[0];
        s_[3] ^= s_[1];
        s_[1] ^= s_[2];
        s_[0] ^= s_[3];
        s_[2] ^= t;
        s_[3] = rotl(s_[3], 45);
        return result;
    }

    // Uniform in [0, bound); bound must be non-zero.
    std::uint64_t below(std::uint64_t bound) { return next() % bound; }

    // Fills dst[0..n) with the stream.
    void fill(std::uint8_t* dst, std::size_t n)
    {
        std::size_t i = 0;
        for (; i + 8 <= n; i += 8) {
            std::uint64_t v = next();
            std::memcpy(dst + i, &v, 8);
        }
        if (i < n) {
            std::uint64_t v = next();
            std::memcpy(dst + i, &v, n - i);
        }
    }

private:
    static std::uint64_t rotl(std::uint64_t x, int k) { return (x << k) | (x >> (64 - k)); }

    std::uint64_t s_[4];
};

} // namespace kiln
