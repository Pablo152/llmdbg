// memo.h - the action cache.
//
// Two steps whose action keys are equal (same rule, command template,
// variables and input contents) produce the same output, so only the first
// one is executed.  A step that finds its key already being executed by
// another worker waits for that result instead of doing the work again.
#pragma once

#include "hash.h"

#include <condition_variable>
#include <cstdint>
#include <mutex>
#include <unordered_map>

namespace kiln {

struct CachedResult {
    Hash128 hash;
    std::uint64_t size = 0;
};

class ActionCache {
public:
    enum class Claim { Run, Reuse };

    // Run: the caller owns the key and must publish() its result.
    // Reuse: out holds the result of an earlier execution (this may wait
    // for a worker that is executing the key right now).
    Claim claim(const Hash128& key, CachedResult& out);
    void publish(const Hash128& key, const CachedResult& r);

    std::uint64_t hits() const;
    std::uint64_t waits() const;
    std::size_t size() const;

private:
    struct Entry {
        bool done = false;
        CachedResult result;
    };

    mutable std::mutex mu_;
    std::condition_variable cv_;
    std::unordered_map<Hash128, Entry, Hash128Hasher> entries_;
    std::uint64_t hits_ = 0;
    std::uint64_t waits_ = 0;
};

} // namespace kiln
