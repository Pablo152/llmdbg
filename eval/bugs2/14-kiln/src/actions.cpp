// actions.cpp - simulated compilers, archivers, linkers and test runners.
#include "actions.h"

#include "prng.h"
#include "strutil.h"

#include <algorithm>
#include <cctype>
#include <cstring>

namespace kiln {

Toolbox::Toolbox(const Graph& g, const Store& store, ActionCache& cache, BufferPool& buffers,
                 BlockingQueue<Record>& blobs)
    : g_(g), store_(store), cache_(cache), buffers_(buffers), blobs_(blobs)
{
}

std::string expand_command(const Graph& g, const Step& s)
{
    const Rule& r = g.rule_of(s);
    const std::string& t = r.command;
    std::string out;
    out.reserve(t.size() + 64);
    std::size_t i = 0;
    while (i < t.size()) {
        char c = t[i];
        if (c != '$' || i + 1 >= t.size()) {
            out.push_back(c);
            ++i;
            continue;
        }
        if (t[i + 1] == '$') {
            out.push_back('$');
            i += 2;
            continue;
        }
        std::size_t b = i + 1;
        std::size_t e = b;
        while (e < t.size() && (std::isalnum(static_cast<unsigned char>(t[e])) || t[e] == '_'))
            ++e;
        std::string_view name(t.data() + b, e - b);
        if (name == "in") {
            for (std::size_t k = 0; k < s.inputs.size(); ++k) {
                if (k > 0)
                    out.push_back(' ');
                out += g.path(s.inputs[k]);
            }
        } else if (name == "out") {
            out += g.path(s.output);
        } else {
            for (const auto& v : s.vars)
                if (v.first == name) {
                    out += v.second;
                    break;
                }
        }
        i = e;
    }
    return out;
}

Hash128 Toolbox::action_key(const Step& s, std::uint64_t& in_bytes) const
{
    const Rule& r = g_.rule_of(s);
    const KindInfo& k = *r.kind;
    Hasher h(k.salt);
    h.str(r.name).str(r.command).u32(s.cost);
    h.u32(static_cast<std::uint32_t>(s.vars.size()));
    for (const auto& v : s.vars)
        h.str(v.first).str(v.second);
    in_bytes = 0;
    h.u32(static_cast<std::uint32_t>(s.inputs.size()));
    for (NodeId n : s.inputs) {
        FileInfo f = store_.get(n);
        h.hash(f.hash).u64(f.size);
        in_bytes += f.size;
    }
    // Implicit inputs (headers, tools) change the result but not the size.
    h.u32(static_cast<std::uint32_t>(s.implicit.size()));
    for (NodeId n : s.implicit)
        h.hash(store_.get(n).hash);
    return h.finish();
}

Hash128 Toolbox::render(const Step& s, const KindInfo& k, const Hash128& key, Buffer& b,
                        std::uint64_t size, ToolCounters& c) const
{
    const std::uint64_t* keys = kind_round_keys[kind_index(k.kind)];
    std::uint8_t* p = b.data();
    Xoshiro256 rng(key.lo ^ mix64(key.hi));
    rng.fill(p, size);
    b.length = size;

    // Each round hashes the whole output and folds the result back into
    // it, so every round depends on the one before.
    const std::uint32_t rounds = s.cost * k.rounds_per_cost;
    Hash128 h = key;
    for (std::uint32_t r = 0; r < rounds; ++r) {
        h = hash128(p, size, h.lo ^ keys[r & 15]);
        if (size >= 16) {
            std::size_t at = static_cast<std::size_t>(h.hi % (size / 8)) * 8;
            if (at + 16 > size)
                at = size - 16;
            std::uint64_t w[2];
            std::memcpy(w, p + at, 16);
            w[0] ^= h.lo;
            w[1] ^= h.hi;
            std::memcpy(p + at, w, 16);
        }
    }
    c.rounds += rounds;
    c.bytes_rendered += size;
    return hash128(p, size, key.hi);
}

StepResult Toolbox::run(StepId id, ToolCounters& c)
{
    const Step& s = g_.steps[id];
    const KindInfo& k = g_.kind_of(s);
    StepResult res;
    res.step = id;

    std::uint64_t in_bytes = 0;
    Hash128 key = action_key(s, in_bytes);

    CachedResult cached;
    if (cache_.claim(key, cached) == ActionCache::Claim::Reuse) {
        ++c.reused;
        res.hash = cached.hash;
        res.size = cached.size;
        res.reused = true;
        return res;
    }

    if (k.buffer) {
        std::uint64_t size = std::min<std::uint64_t>(kind_output_size(k, in_bytes),
                                                     buffers_.buffer_capacity());
        Buffer* b = buffers_.acquire();
        res.hash = render(s, k, key, *b, size, c);
        res.size = size;
        Record rec;
        rec.step = id;
        rec.hash = res.hash;
        rec.size = size;
        rec.buffer = b;
        if (!blobs_.send(rec))
            buffers_.release(b);
    } else {
        // Tools that only touch a timestamp file.
        res.hash = Hasher(key.lo).hash(key).finish();
        res.size = 0;
    }
    ++c.executed;
    cache_.publish(key, CachedResult{res.hash, res.size});
    return res;
}

Hash128 alias_hash(const Graph& g, const Store& store, const Step& s)
{
    Hasher h(g.kind_of(s).salt);
    for (NodeId n : s.inputs)
        h.hash(store.get(n).hash);
    for (NodeId n : s.implicit)
        h.hash(store.get(n).hash);
    return h.finish();
}

} // namespace kiln
