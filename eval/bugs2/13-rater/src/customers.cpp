#include "customers.h"
#include "csv.h"
#include "phone.h"
#include "util.h"

#include <algorithm>

namespace {

const char *const known_plans[] = {"basic", "flex", "family", "unlimited"};
const char *const known_options[] = {"ff", "intl-saver", "weekend-free", "night-owl"};

template <size_t N>
bool one_of(const std::string &s, const char *const (&list)[N])
{
    for (const char *p : list)
        if (s == p)
            return true;
    return false;
}

} // namespace

bool CustomerBook::load(const std::string &path, std::string *err)
{
    std::string text;
    if (!read_file(path, &text)) {
        *err = path + ": cannot read file";
        return false;
    }
    CsvFile csv;
    if (!csv.parse(text, err) || !csv.require({"id", "name", "number", "plan", "options", "ff"}, err)) {
        *err = path + ": " + *err;
        return false;
    }
    int c_id = csv.column("id"), c_name = csv.column("name"), c_number = csv.column("number");
    int c_plan = csv.column("plan"), c_opts = csv.column("options"), c_ff = csv.column("ff");

    for (size_t r = 0; r < csv.rows(); r++) {
        const std::vector<std::string> &row = csv.row(r);
        std::string where = path + ":" + std::to_string(csv.line(r)) + ": ";
        Customer c;
        c.id = row[c_id];
        c.name = row[c_name];
        c.plan = row[c_plan];
        if (c.id.empty() || by_id_.count(c.id)) {
            *err = where + "missing or duplicate customer id '" + c.id + "'";
            return false;
        }
        c.number = normalize_number(row[c_number]);
        if (c.number.empty()) {
            *err = where + "bad number '" + row[c_number] + "'";
            return false;
        }
        if (!one_of(c.plan, known_plans)) {
            *err = where + "unknown plan '" + c.plan + "'";
            return false;
        }
        if (!row[c_opts].empty()) {
            for (const std::string &o : split(row[c_opts], ';')) {
                std::string opt = trim(o);
                if (!one_of(opt, known_options)) {
                    *err = where + "unknown option '" + opt + "'";
                    return false;
                }
                if (std::find(c.options.begin(), c.options.end(), opt) == c.options.end())
                    c.options.push_back(opt);
            }
        }
        if (!row[c_ff].empty()) {
            for (const std::string &f : split(row[c_ff], ';')) {
                std::string n = normalize_number(f);
                if (n.empty()) {
                    *err = where + "bad friends & family number '" + trim(f) + "'";
                    return false;
                }
                if (std::find(c.ff.begin(), c.ff.end(), n) == c.ff.end())
                    c.ff.push_back(n);
            }
            if (c.ff.size() > kMaxFriends) {
                *err = where + "more than " + std::to_string(kMaxFriends) +
                       " friends & family numbers";
                return false;
            }
        }
        if (numbers_.count(c.number)) {
            *err = where + "number " + c.number + " belongs to two customers";
            return false;
        }
        by_id_[c.id] = static_cast<int>(list_.size());
        numbers_[c.number] = static_cast<int>(list_.size());
        list_.push_back(std::move(c));
    }
    return true;
}

int CustomerBook::find(const std::string &id) const
{
    auto it = by_id_.find(id);
    return it == by_id_.end() ? -1 : it->second;
}

int CustomerBook::find_by_number(const std::string &e164) const
{
    auto it = numbers_.find(e164);
    return it == numbers_.end() ? -1 : it->second;
}
