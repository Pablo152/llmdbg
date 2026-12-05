#include "strpool.h"

namespace trl {

int StrPool::intern(const std::string &s)
{
    auto it = ids_.find(s);
    if (it != ids_.end())
        return it->second;
    int id = static_cast<int>(strs_.size());
    strs_.push_back(s);
    ids_.emplace(s, id);
    return id;
}

int StrPool::find(const std::string &s) const
{
    auto it = ids_.find(s);
    return it == ids_.end() ? -1 : it->second;
}

} // namespace trl
