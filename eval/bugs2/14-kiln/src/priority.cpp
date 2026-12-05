// priority.cpp - critical-path priorities.
//
// A step's priority is its own weight plus the largest priority among the
// steps waiting for it, i.e. the length of the longest chain of work that
// cannot start before it finishes.  Running high-priority steps first keeps
// the long chains moving while short side branches fill the gaps.
#include "graph.h"

#include <algorithm>

namespace kiln {

namespace {

std::uint32_t weight(const Graph& g, const Step& s)
{
    const KindInfo& k = g.kind_of(s);
    if (!k.worker)
        return 0;
    return 1 + s.cost * (k.rounds_per_cost > 0 ? k.rounds_per_cost : 1) / 4;
}

} // namespace

void compute_priorities(Graph& g)
{
    // Topological order of the wanted steps (inputs first), by Kahn's
    // algorithm over a scratch copy of the dependency counts.
    std::vector<std::uint32_t> unmet(g.steps.size(), 0);
    std::vector<StepId> order;
    order.reserve(g.wanted.size());
    for (StepId id : g.wanted) {
        unmet[id] = g.steps[id].unmet;
        if (unmet[id] == 0)
            order.push_back(id);
    }
    for (std::size_t i = 0; i < order.size(); ++i)
        for (StepId d : g.steps[order[i]].dependents)
            if (--unmet[d] == 0)
                order.push_back(d);

    for (std::size_t i = order.size(); i-- > 0;) {
        Step& s = g.steps[order[i]];
        std::uint32_t best = 0;
        for (StepId d : s.dependents)
            best = std::max(best, g.steps[d].priority);
        s.priority = best + weight(g, s);
    }
}

} // namespace kiln
