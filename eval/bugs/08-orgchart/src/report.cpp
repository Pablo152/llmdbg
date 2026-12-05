#include "report.h"

#include <algorithm>
#include <cmath>
#include <map>
#include <set>

std::string money(double v)
{
    char raw[64];
    std::snprintf(raw, sizeof raw, "%.2f", v);
    std::string s(raw);
    size_t dot = s.find('.');
    std::string whole = s.substr(0, dot);
    std::string frac = s.substr(dot);
    std::string grouped;
    int n = 0;
    for (size_t i = whole.size(); i-- > 0;) {
        grouped.insert(grouped.begin(), whole[i]);
        if (++n % 3 == 0 && i > 0 && whole[i - 1] != '-')
            grouped.insert(grouped.begin(), ',');
    }
    return grouped + frac;
}

Report::Report(const Roster& roster, const ReportOptions& opts) : roster_(roster), opts_(opts)
{
    computeRollups();
}

void Report::computeRollups()
{
    rollups_.assign(static_cast<size_t>(roster_.size()), Rollup());
    if (roster_.root() < 0)
        return;

    // Iterative post-order walk; org charts can be deep enough that recursion
    // is not worth the risk.
    std::vector<std::pair<int, size_t>> stack;
    stack.emplace_back(roster_.root(), 0);
    while (!stack.empty()) {
        auto& [idx, next] = stack.back();
        const Employee& e = roster_.at(idx);
        if (next < e.reports.size()) {
            int child = e.reports[next++];
            stack.emplace_back(child, 0);
            continue;
        }
        Rollup& r = rollups_[static_cast<size_t>(idx)];
        r.orgSize += 1;
        r.orgPayroll += e.salary;
        int done = idx;
        stack.pop_back();
        if (!stack.empty()) {
            Rollup& parent = rollups_[static_cast<size_t>(stack.back().first)];
            const Rollup& child = rollups_[static_cast<size_t>(done)];
            parent.orgSize += child.orgSize;
            parent.orgPayroll += child.orgPayroll;
            parent.depth = std::max(parent.depth, child.depth + 1);
        }
    }
}

void Report::summary(std::FILE* out) const
{
    std::set<std::string> depts, locations;
    double payroll = 0;
    int managers = 0;
    for (const Employee& e : roster_.all()) {
        depts.insert(e.dept);
        if (!e.location.empty())
            locations.insert(e.location);
        payroll += e.salary;
        if (!e.reports.empty())
            ++managers;
    }
    std::fprintf(out, "Employees:    %d\n", roster_.size());
    std::fprintf(out, "Managers:     %d\n", managers);
    std::fprintf(out, "Departments:  %zu\n", depts.size());
    std::fprintf(out, "Locations:    %zu\n", locations.size());
    std::fprintf(out, "Payroll:      %s\n", money(payroll).c_str());
    if (roster_.root() >= 0) {
        const Employee& top = roster_.at(roster_.root());
        std::fprintf(out, "Top:          %s, %s (org depth %d)\n", top.name.c_str(),
                     top.title.c_str(), rollup(top.index).depth);
    }
}

void Report::treeNode(std::FILE* out, int index, int indent) const
{
    const Employee& e = roster_.at(index);
    const Rollup& r = rollup(index);
    std::string label = std::string(static_cast<size_t>(indent) * 2, ' ') + e.name;
    std::fprintf(out, "  %-34s %-30s %5d %16s\n", label.c_str(), e.title.c_str(), r.orgSize,
                 money(r.orgPayroll).c_str());
    if (indent >= opts_.treeDepth)
        return;
    for (int child : e.reports)
        treeNode(out, child, indent + 1);
}

void Report::tree(std::FILE* out) const
{
    if (roster_.root() < 0)
        return;
    std::fprintf(out, "  %-34s %-30s %5s %16s\n", "Name", "Title", "Org", "Org payroll");
    treeNode(out, roster_.root(), 0);
}

void Report::departments(std::FILE* out) const
{
    struct Dept {
        int heads = 0;
        int managers = 0;
        double payroll = 0;
        long tenureDays = 0;
        std::string lead;
        int leadLevel = 1 << 30;
    };
    std::map<std::string, Dept> depts;
    for (const Employee& e : roster_.all()) {
        Dept& d = depts[e.dept];
        d.heads += 1;
        d.payroll += e.salary;
        if (!e.reports.empty())
            d.managers += 1;
        if (e.hired.valid() && opts_.asOf.valid())
            d.tenureDays += std::max(0L, opts_.asOf.ordinal() - e.hired.ordinal());
        if (e.level >= 0 && e.level < d.leadLevel) {
            d.leadLevel = e.level;
            d.lead = e.name;
        }
    }
    std::fprintf(out, "  %-14s %5s %5s %16s %8s  %s\n", "Department", "Heads", "Mgrs",
                 "Payroll", "Tenure", "Lead");
    for (const auto& [name, d] : depts) {
        double tenure = d.heads ? static_cast<double>(d.tenureDays) / d.heads / 365.25 : 0.0;
        std::fprintf(out, "  %-14s %5d %5d %16s %7.1fy  %s\n", name.c_str(), d.heads,
                     d.managers, money(d.payroll).c_str(), tenure, d.lead.c_str());
    }
}

void Report::spans(std::FILE* out) const
{
    std::vector<int> managers;
    long totalReports = 0;
    for (const Employee& e : roster_.all()) {
        if (e.reports.empty())
            continue;
        managers.push_back(e.index);
        totalReports += static_cast<long>(e.reports.size());
    }
    if (managers.empty())
        return;
    std::stable_sort(managers.begin(), managers.end(), [this](int a, int b) {
        const Employee& ea = roster_.at(a);
        const Employee& eb = roster_.at(b);
        if (ea.reports.size() != eb.reports.size())
            return ea.reports.size() > eb.reports.size();
        return ea.name < eb.name;
    });
    std::fprintf(out, "  Average span of control: %.2f direct reports over %zu managers\n",
                 static_cast<double>(totalReports) / static_cast<double>(managers.size()),
                 managers.size());
    int shown = 0;
    for (int m : managers) {
        if (shown++ >= opts_.topManagers)
            break;
        const Employee& e = roster_.at(m);
        std::fprintf(out, "  %-24s %-14s %3zu direct, org %d\n", e.name.c_str(), e.dept.c_str(),
                     e.reports.size(), rollup(m).orgSize);
    }
}

bool Report::selfCheck(std::FILE* out) const
{
    int total = roster_.size();
    double payroll = 0;
    for (const Employee& e : roster_.all())
        payroll += e.salary;

    int reached = 0;
    double reachedPayroll = 0;
    if (roster_.root() >= 0) {
        reached = rollup(roster_.root()).orgSize;
        reachedPayroll = rollup(roster_.root()).orgPayroll;
    }
    bool ok = reached == total && std::fabs(reachedPayroll - payroll) < 0.005;
    if (ok) {
        std::fprintf(out, "self-check: ok (%d employees, payroll %s)\n", total,
                     money(payroll).c_str());
    } else {
        std::fprintf(out,
                     "self-check: FAILED: org rollup covers %d of %d employees, payroll %s of %s\n",
                     reached, total, money(reachedPayroll).c_str(), money(payroll).c_str());
    }
    return ok;
}
