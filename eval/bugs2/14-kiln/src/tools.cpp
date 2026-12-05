// tools.cpp - targets, commands, query, graph, kinds.
#include "tools.h"

#include "actions.h"
#include "strutil.h"

#include <algorithm>

namespace kiln {

namespace {

struct ToolDesc {
    const char* name;
    const char* help;
    int (*fn)(const std::vector<std::string>&, const Graph&, Console&);
};

int tool_list(const std::vector<std::string>&, const Graph&, Console&);

// Wanted steps in an order where every step follows its inputs.
std::vector<StepId> topo_order(const Graph& g)
{
    std::vector<std::uint32_t> unmet(g.steps.size(), 0);
    std::vector<StepId> order;
    for (StepId id : g.wanted) {
        unmet[id] = g.steps[id].unmet;
        if (unmet[id] == 0)
            order.push_back(id);
    }
    for (std::size_t i = 0; i < order.size(); ++i)
        for (StepId d : g.steps[order[i]].dependents)
            if (--unmet[d] == 0)
                order.push_back(d);
    return order;
}

int tool_targets(const std::vector<std::string>&, const Graph& g, Console& con)
{
    for (NodeId t : g.defaults) {
        StepId p = g.nodes[t].producer;
        std::size_t deps = p == kNone ? 0 : g.steps[p].inputs.size() + g.steps[p].implicit.size();
        con.line(strprintf("%s: %s, %zu inputs", g.path(t).c_str(),
                           p == kNone ? "source" : g.rule_of(g.steps[p]).name.c_str(), deps));
    }
    return 0;
}

int tool_commands(const std::vector<std::string>&, const Graph& g, Console& con)
{
    for (StepId id : topo_order(g)) {
        const Step& s = g.steps[id];
        if (g.kind_of(s).kind == RuleKind::Phony)
            continue;
        con.line(expand_command(g, s));
    }
    return 0;
}

void describe_list(const Graph& g, Console& con, const char* label, const std::vector<NodeId>& v)
{
    if (v.empty())
        return;
    con.line(strprintf("  %s:", label));
    for (NodeId n : v)
        con.line("    " + g.path(n));
}

int tool_query(const std::vector<std::string>& args, const Graph& g, Console& con)
{
    if (args.empty()) {
        con.error("kiln: query needs at least one path");
        return 2;
    }
    int status = 0;
    for (const std::string& a : args) {
        NodeId n = g.find_node(a);
        if (n == kNone) {
            con.error("kiln: unknown path '" + a + "'");
            status = 1;
            continue;
        }
        con.line(a + ":");
        const Node& node = g.nodes[n];
        if (node.source) {
            con.line(strprintf("  source, %llu bytes, seed %016llx",
                               static_cast<unsigned long long>(node.size),
                               static_cast<unsigned long long>(node.seed)));
        } else {
            const Step& s = g.steps[node.producer];
            con.line(strprintf("  built by rule %s (line %d), priority %u%s", g.rule_of(s).name.c_str(),
                               s.line, s.priority, s.wanted ? "" : ", not needed for the targets"));
            describe_list(g, con, "input", s.inputs);
            describe_list(g, con, "implicit", s.implicit);
            describe_list(g, con, "order-only", s.order_only);
        }
        std::vector<NodeId> users;
        for (const Step& s : g.steps) {
            auto uses = [n](const std::vector<NodeId>& v) {
                return std::find(v.begin(), v.end(), n) != v.end();
            };
            if (uses(s.inputs) || uses(s.implicit) || uses(s.order_only))
                users.push_back(s.output);
        }
        describe_list(g, con, "used by", users);
    }
    return status;
}

int tool_graph(const std::vector<std::string>&, const Graph& g, Console& con)
{
    con.line("digraph kiln {");
    con.line("  rankdir=\"LR\";");
    con.line("  node [fontsize=10, shape=box, height=0.25];");
    for (StepId id : g.wanted) {
        const Step& s = g.steps[id];
        con.line(strprintf("  \"s%u\" [label=\"%s\"];", id, g.path(s.output).c_str()));
        for (StepId d : s.dependents)
            con.line(strprintf("  \"s%u\" -> \"s%u\";", id, d));
    }
    con.line("}");
    return 0;
}

int tool_kinds(const std::vector<std::string>&, const Graph& g, Console& con)
{
    std::vector<std::uint32_t> rules(kKindCount, 0);
    for (const Rule& r : g.rules)
        ++rules[kind_index(r.kind->kind)];
    for (std::size_t k = 0; k < kKindCount; ++k) {
        const KindInfo& ki = kind_table[k];
        con.line(strprintf("%-8s rounds/cost %3u  size %u/%u+%u in [%u, %u]  %s%s %u rules", ki.name,
                           ki.rounds_per_cost, ki.size_num, ki.size_den, ki.size_add, ki.size_min,
                           ki.size_max, ki.product ? "product " : "", ki.worker ? "worker" : "inline",
                           rules[k]));
    }
    return 0;
}

const ToolDesc tools[] = {
    {"list", "list the tools", tool_list},
    {"targets", "default targets and their direct inputs", tool_targets},
    {"commands", "command lines of the steps to build, inputs first", tool_commands},
    {"query", "how PATH... is built and what uses it", tool_query},
    {"graph", "the step graph in Graphviz dot format", tool_graph},
    {"kinds", "the rule kinds and their parameters", tool_kinds},
};

int tool_list(const std::vector<std::string>&, const Graph&, Console& con)
{
    for (const ToolDesc& t : tools)
        con.line(strprintf("  %-9s %s", t.name, t.help));
    return 0;
}

} // namespace

int run_tool(const std::string& name, const std::vector<std::string>& args, const Graph& g,
             Console& con)
{
    for (const ToolDesc& t : tools)
        if (name == t.name)
            return t.fn(args, g, con);
    con.error("kiln: unknown tool '" + name + "' (try -t list)");
    return 2;
}

} // namespace kiln
