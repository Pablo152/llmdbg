#include "graph.h"
#include "parser.h"
#include "path.h"
#include "planner.h"
#include "vars.h"

#include <cstdio>
#include <cstring>
#include <map>
#include <string>
#include <vector>

namespace {

void usage()
{
    std::fprintf(stderr,
                 "usage: mkdeps [-C DIR] [-f FILE] [-D NAME=VALUE]... [--order | --dot] [GOAL...]\n"
                 "\n"
                 "Reads DIR/FILE (default ./Buildfile) and the files it includes, and prints\n"
                 "the commands needed to build GOAL (default: the first top-level target),\n"
                 "dependencies first. Exit status: 0 ok, 1 usage, 2 error in the build files.\n");
}

// Path of `p` as seen from directory `dir` (both relative to the project
// root), for $@, $< and $^ in recipes, which run inside the target's
// directory.
std::string relativeTo(const std::string& dir, const std::string& p)
{
    if (dir.empty() || dir == ".")
        return p;
    std::string prefix = dir + "/";
    if (p.compare(0, prefix.size(), prefix) == 0)
        return p.substr(prefix.size());
    std::string up;
    for (size_t i = 0; i <= dir.size(); i = dir.find('/', i) + 1) {
        up += "../";
        if (dir.find('/', i) == std::string::npos)
            break;
    }
    return up + p;
}

bool expandRecipe(const VarTable& vars, const Target& t, std::vector<std::string>& out,
                  std::string& err)
{
    std::map<std::string, std::string> locals;
    locals["@"] = relativeTo(t.dir, t.path);
    std::vector<std::string> seen;
    std::string all;
    for (const std::string& d : t.deps) {
        std::string rel = relativeTo(t.dir, d);
        bool dup = false;
        for (const std::string& s : seen)
            dup = dup || s == rel;
        if (dup)
            continue;
        seen.push_back(rel);
        all += (all.empty() ? "" : " ") + rel;
    }
    locals["<"] = seen.empty() ? "" : seen.front();
    locals["^"] = all;
    for (const std::string& line : t.recipe) {
        std::string cmd;
        if (!vars.expand(line, cmd, err, &locals))
            return false;
        out.push_back(cmd);
    }
    return true;
}

void printDot(const Graph& g)
{
    std::printf("digraph build {\n  rankdir=LR;\n");
    for (const auto& [path, t] : g.targets())
        for (const std::string& d : t.deps)
            std::printf("  \"%s\" -> \"%s\";\n", path.c_str(), canonicalPath(d).c_str());
    std::printf("}\n");
}

} // namespace

int main(int argc, char** argv)
{
    std::string root = ".";
    std::string file = "Buildfile";
    bool orderOnly = false, dot = false;
    std::vector<std::string> goals;
    std::vector<std::pair<std::string, std::string>> overrides;

    for (int i = 1; i < argc; ++i) {
        const char* a = argv[i];
        if (std::strcmp(a, "-C") == 0 && i + 1 < argc) {
            root = argv[++i];
        } else if (std::strcmp(a, "-f") == 0 && i + 1 < argc) {
            file = argv[++i];
        } else if (std::strcmp(a, "-D") == 0 && i + 1 < argc) {
            std::string def = argv[++i];
            size_t eq = def.find('=');
            if (eq == std::string::npos || eq == 0) {
                usage();
                return 1;
            }
            overrides.emplace_back(def.substr(0, eq), def.substr(eq + 1));
        } else if (std::strcmp(a, "--order") == 0) {
            orderOnly = true;
        } else if (std::strcmp(a, "--dot") == 0) {
            dot = true;
        } else if (a[0] == '-') {
            usage();
            return 1;
        } else {
            goals.push_back(a);
        }
    }

    Graph graph;
    VarTable vars;
    Parser parser(root, graph, vars);
    std::string err;
    if (!parser.readFile(file, "", err)) {
        std::fprintf(stderr, "mkdeps: error: %s\n", err.c_str());
        return 2;
    }
    for (const auto& [name, value] : overrides)
        vars.set(name, "=", value);

    if (dot) {
        printDot(graph);
        return 0;
    }

    if (goals.empty()) {
        if (graph.defaultGoal().empty()) {
            std::fprintf(stderr, "mkdeps: error: no targets\n");
            return 2;
        }
        goals.push_back(graph.defaultGoal());
    }

    Planner planner(graph, root);
    for (const std::string& g : goals) {
        if (!planner.plan(g, err)) {
            std::fprintf(stderr, "mkdeps: error: %s\n", err.c_str());
            return 2;
        }
    }

    std::vector<const Target*> work;
    for (const Target* t : planner.steps())
        if (!t->recipe.empty())
            work.push_back(t);

    std::printf("mkdeps: %d build files, %zu targets, %zu sources, %zu steps\n",
                parser.filesRead(), graph.targets().size(), planner.sources().size(),
                work.size());
    int n = 0;
    for (const Target* t : work) {
        ++n;
        if (orderOnly) {
            std::printf("%s\n", t->path.c_str());
            continue;
        }
        std::vector<std::string> cmds;
        if (!expandRecipe(vars, *t, cmds, err)) {
            std::fprintf(stderr, "mkdeps: error: %s:%d: %s\n", t->file.c_str(), t->line,
                         err.c_str());
            return 2;
        }
        std::string where = t->dir.empty() ? "." : t->dir;
        for (const std::string& c : cmds)
            std::printf("[%2d/%zu] %-6s %s\n", n, work.size(), where.c_str(), c.c_str());
    }
    return 0;
}
