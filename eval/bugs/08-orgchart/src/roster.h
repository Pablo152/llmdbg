#pragma once

#include "date.h"
#include "record.h"

#include <string>
#include <unordered_map>
#include <vector>

struct Employee {
    std::string name;
    std::string title;
    std::string dept;
    std::string location;
    Date hired;
    double salary = 0;
    int id = 0;
    int index = -1;          // position in the roster
    int managerIndex = -1;   // -1 for the root
    int level = -1;          // 0 for the root, filled in by OrgBuilder::finish
    bool placeholder = true; // referenced as a manager but no row seen yet
    std::vector<int> reports;
};

// Owns every employee. Employees are addressed by roster index everywhere
// else in the program; the id map is only used while loading.
class Roster {
public:
    Roster();

    // Returns the employee with this id, creating an empty placeholder if
    // the id has not been seen yet (managers may appear after their reports).
    Employee& findOrReserve(int id);

    // Fills in the employee for this row, reusing a placeholder if one exists.
    Employee& upsert(const Record& r);

    Employee* find(int id);
    Employee& at(int index) { return staff_.at(static_cast<size_t>(index)); }
    const Employee& at(int index) const { return staff_.at(static_cast<size_t>(index)); }

    int size() const { return static_cast<int>(staff_.size()); }
    const std::vector<Employee>& all() const { return staff_; }

    int root() const { return root_; }
    void setRoot(int index) { root_ = index; }

private:
    Employee& append(int id);

    std::vector<Employee> staff_;
    std::unordered_map<int, int> byId_;
    int root_ = -1;
};
