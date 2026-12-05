// store.cpp - file table and source hashing.
#include "store.h"

#include "prng.h"

#include <vector>

namespace kiln {

void Store::set(NodeId n, const Hash128& h, std::uint64_t size)
{
    std::lock_guard<std::mutex> g(mu_);
    FileInfo& f = files_[n];
    f.hash = h;
    f.size = size;
    f.present = true;
}

FileInfo Store::get(NodeId n) const
{
    std::lock_guard<std::mutex> g(mu_);
    return files_[n];
}

std::uint32_t Store::present_count() const
{
    std::lock_guard<std::mutex> g(mu_);
    std::uint32_t n = 0;
    for (const FileInfo& f : files_)
        n += f.present ? 1 : 0;
    return n;
}

std::uint64_t hash_sources(const Graph& g, Store& store)
{
    std::vector<std::uint8_t> buf;
    std::uint64_t total = 0;
    for (NodeId n = 0; n < g.nodes.size(); ++n) {
        const Node& node = g.nodes[n];
        if (!node.source)
            continue;
        buf.resize(node.size);
        Xoshiro256 rng(node.seed ^ 0x6B696C6E2F737263ULL);   // "kiln/src"
        rng.fill(buf.data(), buf.size());
        store.set(n, hash128(buf.data(), buf.size(), node.seed), node.size);
        total += node.size;
    }
    return total;
}

} // namespace kiln
