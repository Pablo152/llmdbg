// memo.cpp - action cache with in-flight deduplication.
#include "memo.h"

namespace kiln {

ActionCache::Claim ActionCache::claim(const Hash128& key, CachedResult& out)
{
    std::unique_lock<std::mutex> lk(mu_);
    auto ins = entries_.try_emplace(key);
    if (ins.second)
        return Claim::Run;
    // References to unordered_map elements survive rehashing.
    Entry& e = ins.first->second;
    if (!e.done)
        ++waits_;
    cv_.wait(lk, [&e] { return e.done; });
    ++hits_;
    out = e.result;
    return Claim::Reuse;
}

void ActionCache::publish(const Hash128& key, const CachedResult& r)
{
    {
        std::lock_guard<std::mutex> g(mu_);
        Entry& e = entries_[key];
        e.result = r;
        e.done = true;
    }
    // Waiters for different keys share cv_, so wake them all.
    cv_.notify_all();
}

std::uint64_t ActionCache::hits() const
{
    std::lock_guard<std::mutex> g(mu_);
    return hits_;
}

std::uint64_t ActionCache::waits() const
{
    std::lock_guard<std::mutex> g(mu_);
    return waits_;
}

std::size_t ActionCache::size() const
{
    std::lock_guard<std::mutex> g(mu_);
    return entries_.size();
}

} // namespace kiln
