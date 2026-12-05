// executor.h - wires the scheduler, workers, blob writer and progress
// reporter together and runs one build.
#pragma once

#include "console.h"
#include "graph.h"
#include "store.h"

#include <cstddef>
#include <cstdint>

namespace kiln {

struct BuildOptions {
    unsigned jobs = 4;
    std::size_t buffers = 0;            // 0: jobs + blob_queue + 2
    std::size_t buffer_size = 128 * 1024;
    std::size_t blob_queue = 16;
    std::uint32_t marks = 20;           // progress lines per build
};

struct BuildSummary {
    std::uint32_t steps = 0;
    std::uint64_t executed = 0;
    std::uint64_t reused = 0;
    std::uint64_t aliases = 0;
    std::uint64_t rendered = 0;         // bytes produced by tools
    std::uint64_t rounds = 0;
    std::size_t blobs = 0;
    std::uint64_t blob_bytes = 0;
    std::uint32_t blob_digest = 0;
    std::uint64_t blob_mismatches = 0;
    std::uint32_t unfinished = 0;
    // Diagnostics that depend on timing; printed only with -v.
    std::uint64_t ready_sleeps = 0;
    std::size_t ready_high_water = 0;
    std::uint64_t buffer_waits = 0;
    std::uint64_t queue_full_waits = 0;
    std::uint64_t cache_waits = 0;
    std::uint64_t result_batches = 0;
};

BuildSummary run_build(const Graph& g, Store& store, Console& con, const BuildOptions& opt);

} // namespace kiln
