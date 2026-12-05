#include "builder.h"

#include <algorithm>
#include <deque>

bool OrgBuilder::add(const Record& rec, std::string& err)
{
    if (Employee* existing = roster_.find(rec.id); existing && !existing->placeholder) {
        err = "duplicate employee_id " + std::to_string(rec.id) + " (first seen as " +
              existing->name + ")";
        return false;
    }

    if (rec.managerId == 0) {
        if (roster_.root() >= 0) {
            err = rec.name + " has no manager, but " + roster_.at(roster_.root()).name +
                  " is already the top of the organisation";
            return false;
        }
        Employee& top = roster_.upsert(rec);
        roster_.setRoot(top.index);
        return true;
    }

    if (rec.managerId == rec.id) {
        err = rec.name + " is listed as their own manager";
        return false;
    }

    Employee& manager = roster_.findOrReserve(rec.managerId);
    Employee& self = roster_.upsert(rec);
    self.managerIndex = manager.index;
    manager.reports.push_back(self.index);
    return true;
}

bool OrgBuilder::finish(std::string& err)
{
    for (const Employee& e : roster_.all()) {
        if (e.placeholder) {
            err = "manager_id " + std::to_string(e.id) + " is referenced but has no row";
            return false;
        }
    }
    if (roster_.root() < 0) {
        err = "nobody is at the top of the organisation (every row has a manager_id)";
        return false;
    }

    // Order each manager's reports by name so output is stable regardless of
    // the order of rows in the export.
    for (int i = 0; i < roster_.size(); ++i) {
        Employee& e = roster_.at(i);
        std::sort(e.reports.begin(), e.reports.end(), [this](int a, int b) {
            return roster_.at(a).name < roster_.at(b).name;
        });
    }

    // Breadth-first walk from the root to assign levels and catch cycles.
    std::deque<int> queue;
    queue.push_back(roster_.root());
    roster_.at(roster_.root()).level = 0;
    while (!queue.empty()) {
        int cur = queue.front();
        queue.pop_front();
        for (int r : roster_.at(cur).reports) {
            Employee& child = roster_.at(r);
            if (child.level >= 0) {
                err = "reporting cycle through " + child.name;
                return false;
            }
            child.level = roster_.at(cur).level + 1;
            queue.push_back(r);
        }
    }
    return true;
}
