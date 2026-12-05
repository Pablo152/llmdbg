#pragma once

#include "record.h"
#include "roster.h"

#include <string>

// Turns HR rows into the reporting tree held by a Roster.
class OrgBuilder {
public:
    explicit OrgBuilder(Roster& roster) : roster_(roster) {}

    // Adds one row. Rows may arrive in any order.
    bool add(const Record& rec, std::string& err);

    // Validates the finished tree and assigns levels. Must be called once
    // after the last add().
    bool finish(std::string& err);

private:
    Roster& roster_;
};
