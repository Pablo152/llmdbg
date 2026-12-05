#pragma once

#include "date.h"

#include <string>
#include <vector>

// One row of the HR export.
struct Record {
    int id = 0;
    std::string name;
    std::string title;
    std::string dept;
    std::string location;
    int managerId = 0;   // 0 for the top of the organisation
    double salary = 0;
    Date hired;
    int line = 0;
};

// Maps header names to columns and converts rows to Records. Column order in
// the export is not fixed; extra columns are ignored.
class RecordParser {
public:
    bool setHeader(const std::vector<std::string>& header, std::string& err);
    bool parse(const std::vector<std::string>& fields, int line, Record& out, std::string& err) const;

private:
    int col(const char* name) const;

    std::vector<std::string> header_;
    int id_ = -1, name_ = -1, title_ = -1, dept_ = -1, location_ = -1;
    int manager_ = -1, salary_ = -1, hired_ = -1;
};
