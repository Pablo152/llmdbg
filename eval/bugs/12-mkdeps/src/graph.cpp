#include "graph.h"

#include <algorithm>

bool Graph::addRule(const std::string& path, const std::string& dir,
                    const std::vector<std::string>& deps, const std::vector<std::string>& recipe,
                    const std::string& file, int line, std::string& err)
{
    auto it = targets_.find(path);
    if (it == targets_.end()) {
        Target t;
        t.path = path;
        t.dir = dir;
        t.deps = deps;
        t.recipe = recipe;
        t.file = file;
        t.line = line;
        t.phony = std::find(phonyPending_.begin(), phonyPending_.end(), path) !=
                  phonyPending_.end();
        targets_.emplace(path, std::move(t));
        if (defaultGoal_.empty() && path.find('/') == std::string::npos)
            defaultGoal_ = path;
        return true;
    }

    Target& t = it->second;
    if (!recipe.empty()) {
        if (!t.recipe.empty()) {
            err = "second recipe for '" + path + "' (first given at " + t.file + ":" +
                  std::to_string(t.line) + ")";
            return false;
        }
        t.recipe = recipe;
        t.dir = dir;
        t.file = file;
        t.line = line;
    }
    for (const std::string& d : deps)
        if (std::find(t.deps.begin(), t.deps.end(), d) == t.deps.end())
            t.deps.push_back(d);
    return true;
}

void Graph::markPhony(const std::string& path)
{
    auto it = targets_.find(path);
    if (it != targets_.end())
        it->second.phony = true;
    else
        phonyPending_.push_back(path);
}

const Target* Graph::find(const std::string& path) const
{
    auto it = targets_.find(path);
    return it == targets_.end() ? nullptr : &it->second;
}
