// actions.h - the simulated tools that carry out build steps.
//
// kiln does not run real compilers.  Each rule kind is modelled by a tool
// that reads the contents of the step's inputs (their hashes and sizes),
// produces an output of a kind-specific size and spends a number of mixing
// rounds proportional to the rule's cost on it.  The output depends only on
// the rule, its command template and variables, and the input contents, so
// a build is reproducible no matter how the steps are interleaved.
#pragma once

#include "bufpool.h"
#include "queue.h"
#include "graph.h"
#include "hash.h"
#include "memo.h"
#include "store.h"

#include <cstdint>
#include <string>

namespace kiln {

// Sent by a worker to the scheduler when a step is done.
struct StepResult {
    StepId step = 0;
    Hash128 hash;
    std::uint64_t size = 0;
    bool reused = false;
};

// Sent by a worker to the blob writer: a rendered output to be stored.
struct Record {
    StepId step = 0;
    Hash128 hash;
    std::uint64_t size = 0;
    Buffer* buffer = nullptr;
};

struct ToolCounters {
    std::uint64_t executed = 0;
    std::uint64_t reused = 0;
    std::uint64_t bytes_rendered = 0;
    std::uint64_t rounds = 0;
};

class Toolbox {
public:
    Toolbox(const Graph& g, const Store& store, ActionCache& cache, BufferPool& buffers,
            BlockingQueue<Record>& blobs);

    // Executes (or reuses) step id; called by workers.
    StepResult run(StepId id, ToolCounters& c);

    // The key under which the action cache stores the result of s.
    Hash128 action_key(const Step& s, std::uint64_t& in_bytes) const;

private:
    Hash128 render(const Step& s, const KindInfo& k, const Hash128& key, Buffer& b,
                   std::uint64_t size, ToolCounters& c) const;

    const Graph& g_;
    const Store& store_;
    ActionCache& cache_;
    BufferPool& buffers_;
    BlockingQueue<Record>& blobs_;
};

// The command line of a step with $in, $out and step variables expanded.
std::string expand_command(const Graph& g, const Step& s);

// Result of a step that no tool runs for (phony aliases): combines the
// hashes of the inputs.
Hash128 alias_hash(const Graph& g, const Store& store, const Step& s);

} // namespace kiln
