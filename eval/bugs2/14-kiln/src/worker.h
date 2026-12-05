// worker.h - worker threads.
#pragma once

#include "actions.h"
#include "queue.h"
#include "latch.h"
#include "readyq.h"

#include <mutex>

namespace kiln {

// Sum of the counters of all workers.
class WorkerTotals {
public:
    void add(const ToolCounters& c);
    ToolCounters get() const;

private:
    mutable std::mutex mu_;
    ToolCounters sum_;
};

class Worker {
public:
    Worker(unsigned index, ReadyQueue& ready, Toolbox& tools, BlockingQueue<StepResult>& results,
           Barrier& start, WorkerTotals& totals);

    void run();   // thread body

    unsigned index() const { return index_; }

private:
    void publish();

    const unsigned index_;
    ReadyQueue& ready_;
    Toolbox& tools_;
    BlockingQueue<StepResult>& results_;
    Barrier& start_;
    WorkerTotals& totals_;
    ToolCounters local_;
};

} // namespace kiln
