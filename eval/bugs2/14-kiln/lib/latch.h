// latch.h - one-shot countdown latch and a reusable thread barrier.
#pragma once

#include <condition_variable>
#include <cstdint>
#include <mutex>

namespace kiln {

// Threads calling wait() block until count_down() has been called `count`
// times in total.
class Latch {
public:
    explicit Latch(std::uint32_t count) : count_(count) {}
    Latch(const Latch&) = delete;
    Latch& operator=(const Latch&) = delete;

    void count_down();
    void wait();
    bool done() const;

private:
    mutable std::mutex mu_;
    std::condition_variable cv_;
    std::uint32_t count_;
};

// A group of `parties` threads meet at arrive_and_wait(); none of them
// continues until all have arrived.  The barrier resets itself for the next
// round.
class Barrier {
public:
    explicit Barrier(std::uint32_t parties) : parties_(parties) {}
    Barrier(const Barrier&) = delete;
    Barrier& operator=(const Barrier&) = delete;

    void arrive_and_wait();

private:
    std::mutex mu_;
    std::condition_variable cv_;
    const std::uint32_t parties_;
    std::uint32_t arrived_ = 0;
    std::uint64_t generation_ = 0;
};

} // namespace kiln
