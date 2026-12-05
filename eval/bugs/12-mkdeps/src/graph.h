#pragma once

#include <map>
#include <string>
#include <vector>

struct Target {
    std::string path;                 // canonical, relative to the project root
    std::string dir;                  // directory of the Buildfile that defined it
    std::vector<std::string> deps;    // relative to the project root
    std::vector<std::string> recipe;  // unexpanded command lines
    bool phony = false;
    std::string file;                 // where the recipe (or first rule) was given
    int line = 0;
};

class Graph {
public:
    // Adds or extends the rule for `path` (already canonical). A target may
    // appear in several rules, but only one of them may carry a recipe.
    bool addRule(const std::string& path, const std::string& dir,
                 const std::vector<std::string>& deps, const std::vector<std::string>& recipe,
                 const std::string& file, int line, std::string& err);

    void markPhony(const std::string& path);

    const Target* find(const std::string& path) const;
    const std::map<std::string, Target>& targets() const { return targets_; }
    const std::string& defaultGoal() const { return defaultGoal_; }

private:
    std::map<std::string, Target> targets_;
    std::vector<std::string> phonyPending_;
    std::string defaultGoal_;
};
