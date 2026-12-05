// scheduler.h - the scheduler thread.
//
// The scheduler owns all dynamic dependency state.  It releases a step to
// the ready queue once every step producing one of its inputs has finished
// (subject to pool limits), completes alias steps itself, and processes the
// results workers send back until every wanted step is done.
#pragma once

#include "actions.h"
#include "queue.h"
#include "graph.h"
#include "latch.h"
#include "pools.h"
#include "progress.h"
#include "readyq.h"
#include "store.h"

#include <cstdint>
#include <vector>

namespace kiln {

struct SchedulerStats {
    std::uint64_t released = 0;     // pushed to the ready queue
    std::uint64_t parked = 0;       // held back by a pool limit at least once
    std::uint64_t aliases = 0;      // completed by the scheduler itself
    std::uint64_t results = 0;      // results received from workers
    std::uint64_t reused = 0;       // results that came from the action cache
    std::uint64_t batches = 0;      // recv_all() calls that returned results
};

class Scheduler {
public:
    Scheduler(const Graph& g, Store& store, ReadyQueue& ready, BlockingQueue<StepResult>& results,
              ProgressBoard& progress, Barrier& start, Latch& finished);

    void run();   // thread body

    const SchedulerStats& stats() const { return stats_; }
    std::uint32_t remaining() const { return remaining_; }
    const PoolTable& pools() const { return pools_; }

private:
    void release(StepId id);
    void finish(const StepResult& r);
    void complete_aliases();

    const Graph& g_;
    Store& store_;
    ReadyQueue& ready_;
    BlockingQueue<StepResult>& results_;
    ProgressBoard& progress_;
    Barrier& start_;
    Latch& finished_;

    PoolTable pools_;
    std::vector<std::uint32_t> unmet_;      // per step: producers not yet finished
    std::vector<std::uint8_t> done_;        // per step
    std::vector<StepId> aliases_;           // released alias steps to complete
    std::uint32_t remaining_ = 0;
    SchedulerStats stats_;
};

} // namespace kiln
