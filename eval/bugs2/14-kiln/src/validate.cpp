// validate.cpp - consistency checks on a freshly built graph.
#include "graph.h"

#include "strutil.h"

#include <string>
#include <vector>

namespace kiln {

namespace {

void check_inputs(const Graph& g)
{
    auto check = [&](const Step& s, const std::vector<NodeId>& list) {
        for (NodeId n : list) {
            const Node& node = g.nodes[n];
            if (!node.source && node.producer == kNone)
                throw GraphError(strprintf("line %d: '%s' needs '%s', which is neither a source "
                                           "nor built by any step",
                                           s.line, g.path(s.output).c_str(), g.path(n).c_str()));
        }
    };
    for (const Step& s : g.steps) {
        check(s, s.inputs);
        check(s, s.implicit);
        check(s, s.order_only);
        if (g.kind_of(s).kind != RuleKind::Phony && s.inputs.empty() && s.implicit.empty() &&
            g.kind_of(s).kind != RuleKind::Stamp)
            throw GraphError(strprintf("line %d: '%s' has no inputs", s.line, g.path(s.output).c_str()));
    }
}

// Iterative depth-first search; reports the first cycle found.
void check_cycles(const Graph& g)
{
    enum : std::uint8_t { White, Grey, Black };
    std::vector<std::uint8_t> colour(g.steps.size(), White);
    struct Frame {
        StepId step;
        std::vector<StepId> next;
        std::size_t pos;
    };
    std::vector<Frame> stack;

    for (const Step& root : g.steps) {
        if (colour[root.id] != White)
            continue;
        auto push = [&](StepId id) {
            Frame f{id, {}, 0};
            g.for_each_producer(g.steps[id], [&](StepId p) { f.next.push_back(p); });
            colour[id] = Grey;
            stack.push_back(std::move(f));
        };
        push(root.id);
        while (!stack.empty()) {
            Frame& top = stack.back();
            if (top.pos == top.next.size()) {
                colour[top.step] = Black;
                stack.pop_back();
                continue;
            }
            StepId p = top.next[top.pos++];
            if (colour[p] == Grey) {
                std::string path = g.path(g.steps[p].output);
                for (std::size_t i = stack.size(); i-- > 0;) {
                    path += " -> " + g.path(g.steps[stack[i].step].output);
                    if (stack[i].step == p)
                        break;
                }
                throw GraphError("dependency cycle: " + path);
            }
            if (colour[p] == White)
                push(p);
        }
    }
}

} // namespace

void check_graph(const Graph& g)
{
    check_inputs(g);
    check_cycles(g);
}

} // namespace kiln
