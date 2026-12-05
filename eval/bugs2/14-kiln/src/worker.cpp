// worker.cpp - takes released steps and runs them.
#include "worker.h"

#include <thread>

namespace kiln {

namespace {

constexpr int kIdleSpins = 16;

} // namespace

void WorkerTotals::add(const ToolCounters& c)
{
    std::lock_guard<std::mutex> g(mu_);
    sum_.executed += c.executed;
    sum_.reused += c.reused;
    sum_.bytes_rendered += c.bytes_rendered;
    sum_.rounds += c.rounds;
}

ToolCounters WorkerTotals::get() const
{
    std::lock_guard<std::mutex> g(mu_);
    return sum_;
}

Worker::Worker(unsigned index, ReadyQueue& ready, Toolbox& tools, BlockingQueue<StepResult>& results,
               Barrier& start, WorkerTotals& totals)
    : index_(index), ready_(ready), tools_(tools), results_(results), start_(start), totals_(totals)
{
}

void Worker::publish()
{
    totals_.add(local_);
    local_ = ToolCounters{};
}

void Worker::run()
{
    start_.arrive_and_wait();
    ReadyEntry next;
    for (;;) {
        bool got = ready_.try_recv(next);
        // The steps released by the result we just sent usually show up
        // within microseconds; keep looking briefly before going idle.
        for (int i = 0; !got && i < kIdleSpins; ++i) {
            std::this_thread::yield();
            got = ready_.try_recv(next);
        }
        if (!got) {
            // Nothing queued.  Hand our counters over before going to
            // sleep, so the totals are complete whenever all workers idle.
            publish();
            if (!ready_.recv(next))
                break;
        }
        StepResult r = tools_.run(next.step, local_);
        results_.send(r);
    }
}

} // namespace kiln
