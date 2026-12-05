#include "planner.h"

#include "path.h"

#include <algorithm>

bool Planner::plan(const std::string& goal, std::string& err)
{
    chain_.clear();
    return visit(canonicalPath(goal), "", err);
}

std::string Planner::cycleMessage(const std::string& closing) const
{
    auto from = std::find(chain_.begin(), chain_.end(), closing);
    std::string msg = "dependency cycle: ";
    for (auto it = from; it != chain_.end(); ++it)
        msg += *it + " -> ";
    return msg + closing;
}

bool Planner::visit(const std::string& path, const std::string& neededBy, std::string& err)
{
    const std::string key = canonicalPath(path);
    Mark& mark = marks_[key];
    if (mark == Mark::Done)
        return true;

    const Target* t = graph_.find(key);
    if (!t) {
        if (!fileExists(root_, key)) {
            err = "no rule to make '" + key + "'";
            if (!neededBy.empty())
                err += ", needed by '" + neededBy + "'";
            return false;
        }
        sources_.insert(key);
        mark = Mark::Done;
        return true;
    }

    mark = Mark::Active;
    chain_.push_back(key);
    for (const std::string& dep : t->deps) {
        if (marks_[dep] == Mark::Active) {
            err = cycleMessage(dep);
            return false;
        }
        if (!visit(dep, key, err))
            return false;
    }
    chain_.pop_back();
    mark = Mark::Done;
    steps_.push_back(t);
    return true;
}
