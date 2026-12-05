// latch.cpp - countdown latch and barrier.
#include "latch.h"

namespace kiln {

void Latch::count_down()
{
    std::lock_guard<std::mutex> g(mu_);
    if (count_ == 0)
        return;
    if (--count_ == 0)
        cv_.notify_all();
}

void Latch::wait()
{
    std::unique_lock<std::mutex> lk(mu_);
    cv_.wait(lk, [this] { return count_ == 0; });
}

bool Latch::done() const
{
    std::lock_guard<std::mutex> g(mu_);
    return count_ == 0;
}

void Barrier::arrive_and_wait()
{
    std::unique_lock<std::mutex> lk(mu_);
    const std::uint64_t gen = generation_;
    if (++arrived_ == parties_) {
        arrived_ = 0;
        ++generation_;
        cv_.notify_all();
        return;
    }
    cv_.wait(lk, [this, gen] { return generation_ != gen; });
}

} // namespace kiln
