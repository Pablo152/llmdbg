// String interning for the rules language.  Strings in bytecode, constants
// and host values are carried as small integer ids from one pool, so string
// equality in the VM is integer equality.
#pragma once

#include <string>
#include <unordered_map>
#include <vector>

namespace trl {

class StrPool {
public:
    int intern(const std::string &s);
    // Returns -1 when the string has never been interned.
    int find(const std::string &s) const;
    const std::string &str(int id) const { return strs_[id]; }
    int size() const { return static_cast<int>(strs_.size()); }

private:
    std::vector<std::string> strs_;
    std::unordered_map<std::string, int> ids_;
};

} // namespace trl
