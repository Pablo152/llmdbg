// graph.cpp - building the graph from a parsed manifest.
#include "graph.h"

#include "strutil.h"

#include <algorithm>
#include <unordered_map>

namespace kiln {

NodeId Graph::node_for(std::string_view p)
{
    std::uint32_t id = paths.intern(p);
    if (id == nodes.size()) {
        Node n;
        n.path = id;
        nodes.push_back(n);
    }
    return id;
}

NodeId Graph::find_node(std::string_view p) const
{
    std::uint32_t id = paths.find(p);
    return id == StringTable::npos ? kNone : id;
}

Graph Graph::from_manifest(const Manifest& m)
{
    Graph g;
    g.project = m.project;
    g.version = m.version;

    std::unordered_map<std::string, std::uint32_t> pool_ids;
    g.pools.push_back(Pool{"", 0});
    for (const PoolDecl& p : m.pools) {
        pool_ids.emplace(p.name, static_cast<std::uint32_t>(g.pools.size()));
        g.pools.push_back(Pool{p.name, p.depth});
    }
    auto pool_id = [&](const std::string& name, int line) -> std::uint32_t {
        if (name.empty())
            return 0;
        auto it = pool_ids.find(name);
        if (it == pool_ids.end())
            throw GraphError(strprintf("%s:%d: unknown pool '%s'", m.path.c_str(), line, name.c_str()));
        return it->second;
    };

    std::unordered_map<std::string, std::uint32_t> rule_ids;
    for (const RuleDecl& d : m.rules) {
        Rule r;
        r.name = d.name;
        r.kind = find_kind(d.kind);
        if (!r.kind)
            throw GraphError(strprintf("%s:%d: rule '%s' has unknown kind '%s'", m.path.c_str(),
                                       d.line, d.name.c_str(), d.kind.c_str()));
        r.cost = d.cost;
        r.command = d.command;
        r.pool = pool_id(d.pool, d.line);
        r.description = d.description;
        rule_ids.emplace(r.name, static_cast<std::uint32_t>(g.rules.size()));
        g.rules.push_back(std::move(r));
    }
    // "phony" is always available.
    if (rule_ids.find("phony") == rule_ids.end()) {
        Rule r;
        r.name = "phony";
        r.kind = find_kind("phony");
        r.cost = 0;
        rule_ids.emplace(r.name, static_cast<std::uint32_t>(g.rules.size()));
        g.rules.push_back(std::move(r));
    }

    for (const SourceDecl& s : m.sources) {
        NodeId n = g.node_for(s.path);
        Node& node = g.nodes[n];
        if (node.source)
            throw GraphError(strprintf("%s:%d: source '%s' declared twice", m.path.c_str(), s.line,
                                       s.path.c_str()));
        node.source = true;
        node.size = s.size;
        node.seed = s.seed;
    }

    g.steps.reserve(m.builds.size());
    for (const BuildDecl& b : m.builds) {
        auto rit = rule_ids.find(b.rule);
        if (rit == rule_ids.end())
            throw GraphError(strprintf("%s:%d: unknown rule '%s'", m.path.c_str(), b.line, b.rule.c_str()));
        Step s;
        s.id = static_cast<StepId>(g.steps.size());
        s.rule = rit->second;
        s.line = b.line;
        s.output = g.node_for(b.output);
        Node& out = g.nodes[s.output];
        if (out.source)
            throw GraphError(strprintf("%s:%d: '%s' is a source file and cannot be built",
                                       m.path.c_str(), b.line, b.output.c_str()));
        if (out.producer != kNone)
            throw GraphError(strprintf("%s:%d: '%s' is already built by the step on line %d",
                                       m.path.c_str(), b.line, b.output.c_str(),
                                       g.steps[out.producer].line));
        out.producer = s.id;
        for (const std::string& in : b.inputs)
            s.inputs.push_back(g.node_for(in));
        for (const std::string& in : b.implicit)
            s.implicit.push_back(g.node_for(in));
        for (const std::string& in : b.order_only)
            s.order_only.push_back(g.node_for(in));
        const Rule& r = g.rules[s.rule];
        s.pool = b.pool.empty() ? r.pool : pool_id(b.pool, b.line);
        s.cost = b.cost != 0 ? b.cost : r.cost;
        s.vars = b.vars;
        g.steps.push_back(std::move(s));
    }

    for (const std::string& d : m.defaults) {
        NodeId n = g.find_node(d);
        if (n == kNone || (g.nodes[n].producer == kNone && !g.nodes[n].source))
            throw GraphError(strprintf("%s: unknown default target '%s'", m.path.c_str(), d.c_str()));
        g.defaults.push_back(n);
    }

    check_graph(g);
    return g;
}

void Graph::plan(const std::vector<NodeId>& targets)
{
    for (Step& s : steps) {
        s.wanted = false;
        s.unmet = 0;
        s.dependents.clear();
    }
    wanted.clear();

    // Everything the targets need, transitively.
    std::vector<StepId> stack;
    for (NodeId t : targets) {
        StepId p = nodes[t].producer;
        if (p != kNone && !steps[p].wanted) {
            steps[p].wanted = true;
            stack.push_back(p);
        }
    }
    while (!stack.empty()) {
        StepId id = stack.back();
        stack.pop_back();
        for_each_producer(steps[id], [&](StepId p) {
            if (!steps[p].wanted) {
                steps[p].wanted = true;
                stack.push_back(p);
            }
        });
    }

    for (Step& s : steps) {
        if (!s.wanted)
            continue;
        wanted.push_back(s.id);
        for_each_producer(s, [&](StepId p) {
            steps[p].dependents.push_back(s.id);
            ++s.unmet;
        });
    }
    compute_priorities(*this);
}

} // namespace kiln
