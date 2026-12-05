// intern.h - maps strings to dense ids and back.
#pragma once

#include <cstdint>
#include <deque>
#include <string>
#include <string_view>
#include <unordered_map>

namespace kiln {

class StringTable {
public:
    static constexpr std::uint32_t npos = UINT32_MAX;

    std::uint32_t intern(std::string_view s);
    std::uint32_t find(std::string_view s) const;   // npos if absent
    const std::string& str(std::uint32_t id) const { return strings_[id]; }
    std::uint32_t size() const { return static_cast<std::uint32_t>(strings_.size()); }

private:
    // deque: elements never move, so the views used as keys stay valid.
    std::deque<std::string> strings_;
    std::unordered_map<std::string_view, std::uint32_t> ids_;
};

} // namespace kiln
