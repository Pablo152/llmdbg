// pools.cpp - pool admission.
#include "pools.h"

namespace kiln {

PoolTable::PoolTable(const std::vector<Pool>& pools) : slots_(pools.size())
{
    for (std::size_t i = 0; i < pools.size(); ++i)
        slots_[i].depth = pools[i].depth;
}

bool PoolTable::admit(const Step& s)
{
    Slot& slot = slots_[s.pool];
    if (slot.depth == 0 || slot.running < slot.depth) {
        ++slot.running;
        if (slot.running > slot.peak)
            slot.peak = slot.running;
        return true;
    }
    slot.parked.emplace(order_key(s.priority), s.id);
    return false;
}

StepId PoolTable::release(std::uint32_t p)
{
    Slot& slot = slots_[p];
    if (slot.running > 0)
        --slot.running;
    if (slot.parked.empty())
        return kNone;
    auto first = slot.parked.begin();
    StepId next = first->second;
    slot.parked.erase(first);
    ++slot.running;
    if (slot.running > slot.peak)
        slot.peak = slot.running;
    return next;
}

} // namespace kiln
