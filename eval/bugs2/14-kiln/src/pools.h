// pools.h - concurrency limits for groups of steps (e.g. at most two links
// at a time).  Used only by the scheduler thread.
#pragma once

#include "graph.h"

#include <cstdint>
#include <set>
#include <utility>
#include <vector>

namespace kiln {

class PoolTable {
public:
    explicit PoolTable(const std::vector<Pool>& pools);

    // True if s may start now (its pool slot is taken); otherwise s is
    // parked until a slot frees up.
    bool admit(const Step& s);

    // A step of pool p has finished.  Returns the parked step that takes
    // over its slot, or kNone.
    StepId release(std::uint32_t p);

    std::uint32_t running(std::uint32_t p) const { return slots_[p].running; }
    std::size_t parked(std::uint32_t p) const { return slots_[p].parked.size(); }
    std::uint32_t peak(std::uint32_t p) const { return slots_[p].peak; }

private:
    struct Slot {
        std::uint32_t depth = 0;      // 0: unlimited
        std::uint32_t running = 0;
        std::uint32_t peak = 0;
        // Highest priority first, then lowest id.
        std::set<std::pair<std::uint64_t, StepId>> parked;
    };

    static std::uint64_t order_key(std::uint32_t priority)
    {
        return static_cast<std::uint64_t>(UINT32_MAX - priority);
    }

    std::vector<Slot> slots_;
};

} // namespace kiln
