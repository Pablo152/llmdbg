// graph.h - the build graph: files (nodes) and the steps that produce them.
#pragma once

#include "intern.h"
#include "manifest.h"
#include "rules.h"

#include <cstdint>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace kiln {

using NodeId = std::uint32_t;
using StepId = std::uint32_t;
constexpr std::uint32_t kNone = UINT32_MAX;

class GraphError : public std::runtime_error {
public:
    using std::runtime_error::runtime_error;
};

struct Node {
    std::uint32_t path = 0;
    StepId producer = kNone;    // kNone for source files
    bool source = false;
    std::uint64_t size = 0;     // declared size of a source file
    std::uint64_t seed = 0;     // content seed of a source file
};

struct Pool {
    std::string name;
    std::uint32_t depth = 0;    // 0: unlimited
};

struct Step {
    StepId id = 0;
    std::uint32_t rule = 0;
    NodeId output = 0;
    std::vector<NodeId> inputs;       // explicit, in command-line order
    std::vector<NodeId> implicit;
    std::vector<NodeId> order_only;
    std::uint32_t pool = 0;
    std::uint32_t cost = 0;
    std::vector<std::pair<std::string, std::string>> vars;   // per-step $variables
    int line = 0;

    // Filled in by Graph::plan().
    bool wanted = false;
    std::uint32_t priority = 0;
    std::uint32_t unmet = 0;            // distinct wanted producers among the inputs
    std::vector<StepId> dependents;     // wanted steps that need this one first
};

class Graph {
public:
    // Builds and checks the graph; throws GraphError.
    static Graph from_manifest(const Manifest& m);

    // Selects the steps needed for targets and prepares dependency counts
    // and priorities for them.
    void plan(const std::vector<NodeId>& targets);

    NodeId find_node(std::string_view path) const;   // kNone if unknown
    const std::string& path(NodeId n) const { return paths.str(nodes[n].path); }
    const Rule& rule_of(const Step& s) const { return rules[s.rule]; }
    const KindInfo& kind_of(const Step& s) const { return *rules[s.rule].kind; }

    // Calls f(producer) once for every distinct step producing an input of s.
    template <class F>
    void for_each_producer(const Step& s, F f) const;

    std::string project;
    std::uint32_t version = 0;
    StringTable paths;
    std::vector<Node> nodes;          // indexed by NodeId (== path id)
    std::vector<Step> steps;
    std::vector<Rule> rules;
    std::vector<Pool> pools;          // pools[0] is the unlimited default
    std::vector<NodeId> defaults;
    std::vector<StepId> wanted;       // ascending step ids

private:
    NodeId node_for(std::string_view path);
};

template <class F>
void Graph::for_each_producer(const Step& s, F f) const
{
    std::vector<StepId> seen;
    auto visit = [&](const std::vector<NodeId>& list) {
        for (NodeId n : list) {
            StepId p = nodes[n].producer;
            if (p == kNone)
                continue;
            bool dup = false;
            for (StepId q : seen)
                if (q == p) {
                    dup = true;
                    break;
                }
            if (dup)
                continue;
            seen.push_back(p);
            f(p);
        }
    };
    visit(s.inputs);
    visit(s.implicit);
    visit(s.order_only);
}

// validate.cpp: undefined inputs, duplicate outputs, dependency cycles.
void check_graph(const Graph& g);

// priority.cpp: longest-path priorities over the wanted steps.
void compute_priorities(Graph& g);

} // namespace kiln
