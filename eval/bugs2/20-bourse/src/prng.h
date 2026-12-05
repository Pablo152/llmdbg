// Small deterministic generator for the randomised auction end times.
#pragma once

#include <cstdint>
#include <string_view>

class Prng {
public:
    explicit Prng(uint64_t seed) : s_(seed ? seed : 0x9e3779b97f4a7c15ULL) {}

    uint64_t next()
    {
        // xorshift64*
        s_ ^= s_ >> 12;
        s_ ^= s_ << 25;
        s_ ^= s_ >> 27;
        return s_ * 0x2545f4914f6cdd1dULL;
    }

    // Uniform in [0, n).
    uint64_t below(uint64_t n) { return n == 0 ? 0 : next() % n; }

    static uint64_t seed_from(std::string_view s, uint64_t salt)
    {
        uint64_t h = 0xcbf29ce484222325ULL ^ salt;
        for (unsigned char c : s) {
            h ^= c;
            h *= 0x100000001b3ULL;
        }
        return h;
    }

private:
    uint64_t s_;
};
