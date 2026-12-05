// progress.h - progress lines.
//
// The scheduler counts finished steps on the board; a reporter thread
// prints a line each time another 5% of the steps are done.
#pragma once

#include "console.h"

#include <condition_variable>
#include <cstdint>
#include <mutex>

namespace kiln {

class ProgressBoard {
public:
    ProgressBoard(std::uint32_t total, std::uint32_t marks);

    void advance(std::uint32_t n = 1);   // scheduler
    void finish();                       // no more advances; the reporter drains and exits

    // Reporter side: blocks until the next mark has been passed or the
    // board is finished.  Returns false when finished and every mark has
    // been handed out; otherwise sets mark and done.
    bool next_mark(std::uint32_t& mark, std::uint32_t& done);

    std::uint32_t total() const { return total_; }
    std::uint32_t marks() const { return marks_; }
    std::uint32_t done() const;

private:
    std::uint32_t threshold(std::uint32_t mark) const;

    const std::uint32_t total_;
    const std::uint32_t marks_;
    mutable std::mutex mu_;
    std::condition_variable cv_;
    std::uint32_t done_ = 0;
    std::uint32_t next_ = 1;        // next mark to report
    bool finished_ = false;
};

// Thread body: prints one line per mark until the board is finished.
void report_progress(ProgressBoard& board, Console& con);

} // namespace kiln
