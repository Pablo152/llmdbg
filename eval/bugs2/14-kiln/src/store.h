// store.h - what is known about each file once it exists.
#pragma once

#include "graph.h"
#include "hash.h"

#include <cstdint>
#include <mutex>
#include <vector>

namespace kiln {

struct FileInfo {
    Hash128 hash;
    std::uint64_t size = 0;
    bool present = false;
};

// Content hash and size per node.  Sources are filled in before the build
// starts; the scheduler records each output as its step completes, before
// any step reading it is released, so readers always find their inputs.
class Store {
public:
    explicit Store(std::size_t nodes) : files_(nodes) {}

    void set(NodeId n, const Hash128& h, std::uint64_t size);
    FileInfo get(NodeId n) const;
    std::uint32_t present_count() const;

private:
    mutable std::mutex mu_;
    std::vector<FileInfo> files_;
};

// Synthesises the content of every source file from its seed and records
// its hash; returns the total number of bytes hashed.
std::uint64_t hash_sources(const Graph& g, Store& store);

} // namespace kiln
