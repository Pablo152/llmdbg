// report.cpp - header, plan and final report.
#include "report.h"

#include "hash.h"
#include "strutil.h"

#include <algorithm>
#include <string>
#include <vector>

namespace kiln {

namespace {

std::uint32_t count_sources(const Graph& g)
{
    std::uint32_t n = 0;
    for (const Node& node : g.nodes)
        n += node.source ? 1 : 0;
    return n;
}

std::string pool_list(const Graph& g)
{
    std::vector<std::string> parts;
    for (std::size_t i = 1; i < g.pools.size(); ++i)
        parts.push_back(strprintf("%s=%u", g.pools[i].name.c_str(), g.pools[i].depth));
    return parts.empty() ? std::string("none") : join(parts, " ");
}

} // namespace

void print_header(const Graph& g, Console& con, unsigned jobs, std::uint64_t source_bytes)
{
    con.line(strprintf("kiln: %s: %zu steps to build, %u source files (%s)", g.project.c_str(),
                       g.wanted.size(), count_sources(g), human_bytes(source_bytes).c_str()));
    con.line(strprintf("kiln: %u workers, pools: %s", jobs, pool_list(g).c_str()));
}

void print_plan(const Graph& g, Console& con)
{
    std::vector<std::uint32_t> per_kind(kKindCount, 0);
    std::vector<std::uint32_t> per_pool(g.pools.size(), 0);
    std::uint32_t longest = 0;
    std::uint32_t roots = 0;
    for (StepId id : g.wanted) {
        const Step& s = g.steps[id];
        ++per_kind[kind_index(g.kind_of(s).kind)];
        ++per_pool[s.pool];
        longest = std::max(longest, s.priority);
        if (s.unmet == 0)
            ++roots;
    }
    for (std::size_t k = 0; k < kKindCount; ++k)
        if (per_kind[k] != 0)
            con.line(strprintf("  %-8s %6u steps", kind_table[k].name, per_kind[k]));
    for (std::size_t p = 1; p < g.pools.size(); ++p)
        con.line(strprintf("  pool %-6s depth %u, %u steps", g.pools[p].name.c_str(),
                           g.pools[p].depth, per_pool[p]));
    con.line(strprintf("  %u steps can start immediately; critical path weight %u", roots, longest));
}

void print_report(const Graph& g, const Store& store, const BuildSummary& s, Console& con,
                  bool verbose)
{
    if (s.unfinished != 0) {
        con.line(strprintf("kiln: build stopped with %u of %u steps unfinished", s.unfinished, s.steps));
        return;
    }
    con.line(strprintf("kiln: build complete: %u steps (%s executed, %s reused, %s aliases)", s.steps,
                       group_digits(s.executed).c_str(), group_digits(s.reused).c_str(),
                       group_digits(s.aliases).c_str()));
    con.line(strprintf("kiln: %s blobs, %s, digest %08x", group_digits(s.blobs).c_str(),
                       human_bytes(s.blob_bytes).c_str(), s.blob_digest));
    if (s.blob_mismatches != 0)
        con.line(strprintf("kiln: warning: %s blobs with equal hashes but different contents",
                           group_digits(s.blob_mismatches).c_str()));
    if (verbose) {
        con.error(strprintf("stats: %s bytes rendered in %s rounds", group_digits(s.rendered).c_str(),
                            group_digits(s.rounds).c_str()));
        con.error(strprintf("stats: ready queue: %s sleeps, high water %zu",
                            group_digits(s.ready_sleeps).c_str(), s.ready_high_water));
        con.error(strprintf("stats: %s buffer waits, %s blob queue waits, %s cache waits, %s result batches",
                            group_digits(s.buffer_waits).c_str(), group_digits(s.queue_full_waits).c_str(),
                            group_digits(s.cache_waits).c_str(), group_digits(s.result_batches).c_str()));
    }

    struct Line {
        std::string path;
        Hash128 hash;
        std::uint64_t size;
    };
    std::vector<Line> lines;
    for (StepId id : g.wanted) {
        const Step& s2 = g.steps[id];
        if (!g.kind_of(s2).product)
            continue;
        FileInfo f = store.get(s2.output);
        lines.push_back(Line{g.path(s2.output), f.hash, f.size});
    }
    std::sort(lines.begin(), lines.end(), [](const Line& a, const Line& b) { return a.path < b.path; });
    con.line(strprintf("kiln: %zu products:", lines.size()));
    for (const Line& l : lines)
        con.line(strprintf("%s %8llu  %s", to_hex(l.hash).c_str(),
                           static_cast<unsigned long long>(l.size), l.path.c_str()));
}

} // namespace kiln
