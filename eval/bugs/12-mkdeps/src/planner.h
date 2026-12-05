#pragma once

#include "graph.h"

#include <map>
#include <set>
#include <string>
#include <vector>

// Orders the targets needed for a set of goals so that every target comes
// after everything it depends on.
class Planner {
public:
    Planner(const Graph& graph, const std::string& root) : graph_(graph), root_(root) {}

    bool plan(const std::string& goal, std::string& err);

    // Targets with rules, dependencies first.
    const std::vector<const Target*>& steps() const { return steps_; }
    // Leaf files that exist on disk and have no rule.
    const std::set<std::string>& sources() const { return sources_; }

private:
    enum class Mark { None, Active, Done };

    bool visit(const std::string& path, const std::string& neededBy, std::string& err);
    std::string cycleMessage(const std::string& closing) const;

    const Graph& graph_;
    std::string root_;
    std::map<std::string, Mark> marks_;
    std::vector<std::string> chain_;
    std::vector<const Target*> steps_;
    std::set<std::string> sources_;
};
