#include "record.h"

#include <cctype>
#include <cerrno>
#include <cstdlib>

namespace {

std::string trim(const std::string& s)
{
    size_t b = 0, e = s.size();
    while (b < e && std::isspace(static_cast<unsigned char>(s[b])))
        ++b;
    while (e > b && std::isspace(static_cast<unsigned char>(s[e - 1])))
        --e;
    return s.substr(b, e - b);
}

std::string lower(std::string s)
{
    for (char& c : s)
        c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
    return s;
}

bool toInt(const std::string& s, int& out)
{
    if (s.empty())
        return false;
    errno = 0;
    char* end = nullptr;
    long v = std::strtol(s.c_str(), &end, 10);
    if (errno != 0 || *end != '\0' || v < 0 || v > 9999999)
        return false;
    out = static_cast<int>(v);
    return true;
}

// Salaries are exported as plain numbers, optionally with thousands
// separators ("98,500.00") which arrive quoted.
bool toMoney(const std::string& s, double& out)
{
    std::string digits;
    for (char c : s) {
        if (c == ',' || c == '_')
            continue;
        digits.push_back(c);
    }
    if (digits.empty())
        return false;
    errno = 0;
    char* end = nullptr;
    double v = std::strtod(digits.c_str(), &end);
    if (errno != 0 || *end != '\0' || v < 0)
        return false;
    out = v;
    return true;
}

} // namespace

int RecordParser::col(const char* name) const
{
    for (size_t i = 0; i < header_.size(); ++i)
        if (header_[i] == name)
            return static_cast<int>(i);
    return -1;
}

bool RecordParser::setHeader(const std::vector<std::string>& header, std::string& err)
{
    header_.clear();
    for (const std::string& h : header)
        header_.push_back(lower(trim(h)));

    id_ = col("employee_id");
    name_ = col("name");
    title_ = col("title");
    dept_ = col("department");
    location_ = col("location");
    manager_ = col("manager_id");
    salary_ = col("salary");
    hired_ = col("hire_date");

    const char* missing = nullptr;
    if (id_ < 0)
        missing = "employee_id";
    else if (name_ < 0)
        missing = "name";
    else if (manager_ < 0)
        missing = "manager_id";
    else if (dept_ < 0)
        missing = "department";
    if (missing) {
        err = std::string("missing column '") + missing + "'";
        return false;
    }
    return true;
}

bool RecordParser::parse(const std::vector<std::string>& fields, int line, Record& out,
                         std::string& err) const
{
    auto field = [&](int c) -> std::string {
        if (c < 0 || static_cast<size_t>(c) >= fields.size())
            return std::string();
        return trim(fields[static_cast<size_t>(c)]);
    };

    if (fields.size() < header_.size()) {
        err = "expected " + std::to_string(header_.size()) + " fields, got " +
              std::to_string(fields.size());
        return false;
    }

    Record r;
    r.line = line;
    if (!toInt(field(id_), r.id) || r.id == 0) {
        err = "bad employee_id '" + field(id_) + "'";
        return false;
    }
    r.name = field(name_);
    if (r.name.empty()) {
        err = "empty name";
        return false;
    }
    r.title = field(title_);
    r.dept = field(dept_);
    r.location = field(location_);

    std::string mgr = field(manager_);
    if (mgr.empty())
        r.managerId = 0;
    else if (!toInt(mgr, r.managerId)) {
        err = "bad manager_id '" + mgr + "'";
        return false;
    }

    std::string sal = field(salary_);
    if (!sal.empty() && !toMoney(sal, r.salary)) {
        err = "bad salary '" + sal + "'";
        return false;
    }

    std::string hired = field(hired_);
    if (!hired.empty() && !Date::parse(hired, r.hired)) {
        err = "bad hire_date '" + hired + "'";
        return false;
    }

    out = r;
    return true;
}
