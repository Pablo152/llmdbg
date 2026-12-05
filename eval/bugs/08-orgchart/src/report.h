#pragma once

#include "date.h"
#include "roster.h"

#include <cstdio>
#include <string>
#include <vector>

// Per-employee rollups over the reporting tree.
struct Rollup {
    int orgSize = 0;        // the employee plus everyone below them
    double orgPayroll = 0;  // salaries of the same set
    int depth = 0;          // levels below this employee
};

struct ReportOptions {
    int treeDepth = 2;
    int topManagers = 5;
    Date asOf;
};

class Report {
public:
    Report(const Roster& roster, const ReportOptions& opts);

    void summary(std::FILE* out) const;
    void tree(std::FILE* out) const;
    void departments(std::FILE* out) const;
    void spans(std::FILE* out) const;

    // Cross-checks the rollups against the flat roster. Prints one line and
    // returns false if they disagree.
    bool selfCheck(std::FILE* out) const;

    const Rollup& rollup(int index) const { return rollups_[static_cast<size_t>(index)]; }

private:
    void computeRollups();
    void treeNode(std::FILE* out, int index, int indent) const;

    const Roster& roster_;
    ReportOptions opts_;
    std::vector<Rollup> rollups_;
};

std::string money(double v);
