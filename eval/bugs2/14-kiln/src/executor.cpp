// executor.cpp - thread setup and teardown for one build.
#include "executor.h"

#include "actions.h"
#include "bufpool.h"
#include "queue.h"
#include "latch.h"
#include "memo.h"
#include "progress.h"
#include "readyq.h"
#include "scheduler.h"
#include "worker.h"
#include "writer.h"

#include <memory>
#include <thread>
#include <vector>

namespace kiln {

BuildSummary run_build(const Graph& g, Store& store, Console& con, const BuildOptions& opt)
{
    const unsigned jobs = opt.jobs == 0 ? 1 : opt.jobs;

    ReadyQueue ready(0, g.wanted.size());
    BlockingQueue<StepResult> results;
    BlockingQueue<Record> blobs(opt.blob_queue);
    const std::size_t nbuffers = opt.buffers != 0 ? opt.buffers : jobs + opt.blob_queue + 2;
    BufferPool buffers(nbuffers, opt.buffer_size);
    ActionCache cache;
    ProgressBoard progress(static_cast<std::uint32_t>(g.wanted.size()), opt.marks);
    Barrier start(jobs + 1);
    Latch finished(1);
    WorkerTotals totals;

    Toolbox tools(g, store, cache, buffers, blobs);
    Scheduler sched(g, store, ready, results, progress, start, finished);
    BlobWriter writer(blobs, buffers);

    std::vector<std::unique_ptr<Worker>> workers;
    for (unsigned i = 0; i < jobs; ++i)
        workers.push_back(std::make_unique<Worker>(i, ready, tools, results, start, totals));

    std::thread writer_thread([&writer] { writer.run(); });
    std::thread progress_thread([&progress, &con] { report_progress(progress, con); });
    std::vector<std::thread> worker_threads;
    for (auto& w : workers)
        worker_threads.emplace_back([&w] { w->run(); });
    std::thread sched_thread([&sched] { sched.run(); });

    finished.wait();

    progress.finish();
    progress_thread.join();
    sched_thread.join();
    for (auto& t : worker_threads)
        t.join();
    blobs.close();
    writer_thread.join();
    results.close();

    BuildSummary s;
    ToolCounters tc = totals.get();
    s.steps = static_cast<std::uint32_t>(g.wanted.size());
    s.executed = tc.executed;
    s.reused = tc.reused;
    s.aliases = sched.stats().aliases;
    s.rendered = tc.bytes_rendered;
    s.rounds = tc.rounds;
    s.blobs = writer.blobs();
    s.blob_bytes = writer.bytes();
    s.blob_digest = writer.digest();
    s.blob_mismatches = writer.mismatches();
    s.unfinished = sched.remaining();
    QueueStats rs = ready.stats();
    s.ready_sleeps = rs.empty_waits;
    s.ready_high_water = rs.high_water;
    s.buffer_waits = buffers.waits();
    s.queue_full_waits = blobs.stats().full_waits;
    s.cache_waits = cache.waits();
    s.result_batches = sched.stats().batches;
    return s;
}

} // namespace kiln
