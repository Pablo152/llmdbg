// scheduler.cpp - dependency tracking and dispatch.
#include "scheduler.h"

#include <cassert>

namespace kiln {

Scheduler::Scheduler(const Graph& g, Store& store, ReadyQueue& ready,
                     BlockingQueue<StepResult>& results, ProgressBoard& progress, Barrier& start,
                     Latch& finished)
    : g_(g),
      store_(store),
      ready_(ready),
      results_(results),
      progress_(progress),
      start_(start),
      finished_(finished),
      pools_(g.pools),
      unmet_(g.steps.size(), 0),
      done_(g.steps.size(), 0)
{
    for (StepId id : g.wanted)
        unmet_[id] = g.steps[id].unmet;
    remaining_ = static_cast<std::uint32_t>(g.wanted.size());
}

void Scheduler::release(StepId id)
{
    const Step& s = g_.steps[id];
    if (!g_.kind_of(s).worker) {
        aliases_.push_back(id);
        return;
    }
    if (!pools_.admit(s)) {
        ++stats_.parked;
        return;
    }
    ++stats_.released;
    ready_.send(ReadyEntry{s.priority, id});
}

void Scheduler::finish(const StepResult& r)
{
    const Step& s = g_.steps[r.step];
    assert(!done_[r.step]);
    done_[r.step] = 1;
    store_.set(s.output, r.hash, r.size);
    --remaining_;

    if (g_.kind_of(s).worker) {
        StepId next = pools_.release(s.pool);
        if (next != kNone) {
            ++stats_.released;
            ready_.send(ReadyEntry{g_.steps[next].priority, next});
        }
    }
    for (StepId d : s.dependents)
        if (--unmet_[d] == 0)
            release(d);
    progress_.advance();
}

void Scheduler::complete_aliases()
{
    while (!aliases_.empty()) {
        StepId id = aliases_.back();
        aliases_.pop_back();
        StepResult r;
        r.step = id;
        r.hash = alias_hash(g_, store_, g_.steps[id]);
        r.size = 0;
        ++stats_.aliases;
        finish(r);
    }
}

void Scheduler::run()
{
    // Queue everything that can start right away before the workers look
    // at the queue for the first time.
    for (StepId id : g_.wanted)
        if (unmet_[id] == 0)
            release(id);
    complete_aliases();
    start_.arrive_and_wait();

    std::vector<StepResult> batch;
    while (remaining_ > 0) {
        batch.clear();
        if (results_.recv_all(batch) == 0)
            break;
        ++stats_.batches;
        for (const StepResult& r : batch) {
            ++stats_.results;
            if (r.reused)
                ++stats_.reused;
            finish(r);
        }
        complete_aliases();
    }

    ready_.close();
    finished_.count_down();
}

} // namespace kiln
