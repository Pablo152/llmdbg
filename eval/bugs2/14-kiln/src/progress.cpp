// progress.cpp - progress board and reporter.
#include "progress.h"

#include "strutil.h"

namespace kiln {

ProgressBoard::ProgressBoard(std::uint32_t total, std::uint32_t marks)
    : total_(total), marks_(marks == 0 ? 1 : marks)
{
}

std::uint32_t ProgressBoard::threshold(std::uint32_t mark) const
{
    // Smallest count that is at least mark/marks of the total.
    std::uint64_t t = static_cast<std::uint64_t>(total_) * mark + marks_ - 1;
    return static_cast<std::uint32_t>(t / marks_);
}

void ProgressBoard::advance(std::uint32_t n)
{
    bool crossed;
    {
        std::lock_guard<std::mutex> g(mu_);
        done_ += n;
        crossed = next_ <= marks_ && done_ >= threshold(next_);
    }
    if (crossed)
        cv_.notify_one();
}

void ProgressBoard::finish()
{
    {
        std::lock_guard<std::mutex> g(mu_);
        finished_ = true;
    }
    cv_.notify_one();
}

bool ProgressBoard::next_mark(std::uint32_t& mark, std::uint32_t& done)
{
    std::unique_lock<std::mutex> lk(mu_);
    cv_.wait(lk, [this] { return finished_ || (next_ <= marks_ && done_ >= threshold(next_)); });
    if (next_ > marks_ || done_ < threshold(next_))
        return false;
    mark = next_++;
    done = threshold(mark);
    return true;
}

std::uint32_t ProgressBoard::done() const
{
    std::lock_guard<std::mutex> g(mu_);
    return done_;
}

void report_progress(ProgressBoard& board, Console& con)
{
    std::uint32_t mark;
    std::uint32_t done;
    while (board.next_mark(mark, done)) {
        unsigned pct = static_cast<unsigned>(100ULL * mark / board.marks());
        con.status(strprintf("[%3u%%] %u/%u steps", pct, done, board.total()));
    }
}

} // namespace kiln
