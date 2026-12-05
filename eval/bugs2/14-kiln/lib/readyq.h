// readyq.h - the queue of runnable build steps.
//
// The scheduler queues a step once all of its inputs exist; workers take
// the step with the highest priority (longest remaining critical path),
// ties broken by the lower step id.
#pragma once

#include "queue.h"

#include <cstdint>

namespace kiln {

struct ReadyEntry {
    std::uint32_t priority = 0;
    std::uint32_t step = 0;

    bool before(const ReadyEntry& o) const
    {
        if (priority != o.priority)
            return priority > o.priority;
        return step < o.step;
    }
};

using ReadyQueue = BlockingQueue<ReadyEntry, HeapStore<ReadyEntry>>;

} // namespace kiln
