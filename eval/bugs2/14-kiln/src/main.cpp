// main.cpp - kiln: a parallel build executor for .kiln manifests.
#include "executor.h"
#include "graph.h"
#include "lexer.h"
#include "manifest.h"
#include "options.h"
#include "report.h"
#include "store.h"
#include "tools.h"

#include <cstdio>
#include <exception>
#include <string>
#include <vector>

using namespace kiln;

namespace {

std::vector<NodeId> resolve_targets(const Graph& g, const Options& opt)
{
    if (opt.targets.empty())
        return g.defaults;
    std::vector<NodeId> out;
    for (const std::string& t : opt.targets) {
        NodeId n = g.find_node(t);
        if (n == kNone)
            throw GraphError("unknown target '" + t + "'");
        out.push_back(n);
    }
    return out;
}

} // namespace

int main(int argc, char** argv)
{
    Options opt;
    std::string err;
    if (!parse_options(argc, argv, opt, err)) {
        std::fprintf(stderr, "kiln: %s\n%s", err.c_str(), usage_text());
        return 2;
    }
    if (opt.help) {
        std::fputs(usage_text(), stdout);
        return 0;
    }

    try {
        Manifest m = load_manifest(opt.manifest);
        Graph g = Graph::from_manifest(m);
        g.plan(resolve_targets(g, opt));

        Console con(stdout, stderr, opt.quiet);
        if (!opt.tool.empty())
            return run_tool(opt.tool, opt.tool_args, g, con);

        Store store(g.nodes.size());
        std::uint64_t source_bytes = hash_sources(g, store);
        print_header(g, con, opt.jobs, source_bytes);
        if (opt.dry_run) {
            print_plan(g, con);
            return 0;
        }

        BuildOptions bopt;
        bopt.jobs = opt.jobs;
        bopt.buffers = opt.buffers;
        BuildSummary s = run_build(g, store, con, bopt);
        print_report(g, store, s, con, opt.verbose);
        return s.unfinished == 0 && s.blob_mismatches == 0 ? 0 : 1;
    } catch (const ManifestError& e) {
        std::fprintf(stderr, "kiln: %s\n", e.what());
        return 2;
    } catch (const GraphError& e) {
        std::fprintf(stderr, "kiln: %s\n", e.what());
        return 2;
    } catch (const std::exception& e) {
        std::fprintf(stderr, "kiln: internal error: %s\n", e.what());
        return 3;
    }
}
