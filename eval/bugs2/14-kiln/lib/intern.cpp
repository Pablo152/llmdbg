// intern.cpp - string interning.
#include "intern.h"

namespace kiln {

std::uint32_t StringTable::intern(std::string_view s)
{
    auto it = ids_.find(s);
    if (it != ids_.end())
        return it->second;
    std::uint32_t id = static_cast<std::uint32_t>(strings_.size());
    strings_.emplace_back(s);
    ids_.emplace(std::string_view(strings_.back()), id);
    return id;
}

std::uint32_t StringTable::find(std::string_view s) const
{
    auto it = ids_.find(s);
    return it == ids_.end() ? npos : it->second;
}

} // namespace kiln
