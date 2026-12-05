// rules.cpp - lookups over the generated kind table.
#include "rules.h"

namespace kiln {

const KindInfo* find_kind(std::string_view name)
{
    for (const KindInfo& k : kind_table)
        if (name == k.name)
            return &k;
    return nullptr;
}

std::uint64_t kind_output_size(const KindInfo& k, std::uint64_t in_bytes)
{
    std::uint64_t n = in_bytes * k.size_num / k.size_den + k.size_add;
    if (n < k.size_min)
        n = k.size_min;
    if (n > k.size_max)
        n = k.size_max;
    return n;
}

} // namespace kiln
