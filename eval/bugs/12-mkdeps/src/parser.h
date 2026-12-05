#pragma once

#include "graph.h"
#include "vars.h"

#include <set>
#include <string>
#include <vector>

// Reads a tree of Buildfiles.
//
//   NAME = value | NAME := value | NAME += value | NAME ?= value
//   include FILE          read FILE (relative to this file) in the same scope
//   subdir DIR            read DIR/Buildfile; its paths are relative to DIR
//   targets: deps         a rule; recipe lines follow, indented with a tab
//   .PHONY: targets
//
// A trailing backslash joins a line with the next. '#' starts a comment
// outside recipes.
class Parser {
public:
    Parser(const std::string& root, Graph& graph, VarTable& vars)
        : root_(root), graph_(graph), vars_(vars) {}

    bool readFile(const std::string& file, const std::string& dir, std::string& err);

    int filesRead() const { return filesRead_; }

private:
    struct Line {
        std::string text;
        int number = 0;
        bool recipe = false;
    };
    bool readLines(const std::string& file, std::vector<Line>& lines, std::string& err);
    bool flushRule(std::string& err);

    std::string root_;
    Graph& graph_;
    VarTable& vars_;
    std::set<std::string> active_;  // files currently being read, to stop include loops
    int filesRead_ = 0;

    // The rule whose recipe lines are being collected.
    bool inRule_ = false;
    std::vector<std::string> ruleTargets_;
    std::vector<std::string> ruleDeps_;
    std::vector<std::string> ruleRecipe_;
    std::string ruleDir_;
    std::string ruleFile_;
    int ruleLine_ = 0;
};
