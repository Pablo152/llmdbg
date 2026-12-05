#include "depth_feed.h"

#include "crc32.h"

namespace {

struct UpdateMsg {
    uint64_t order_id;
    int64_t px;
    int64_t shown;
    int64_t open;
    int32_t instr;
    uint8_t side;
    uint8_t kind; // 1 update, 2 delete
    uint8_t pad[2];
};

} // namespace

DepthFeed::DepthFeed(MdBus& md, ExecBus& exec, TimerQueue& timers) : timers_(timers)
{
    trades_ = md.on_any_trade([this](const TradeEvent& e) { on_trade(e); });
    execs_ = exec.connect([this](const ExecReport& r) { on_exec(r); });
}

void DepthFeed::emit(const void* msg, size_t n)
{
    crc_ = crc32_update(crc_, msg, n);
}

void DepthFeed::on_trade(const TradeEvent& e)
{
    touch(e.buy_order, e.buy_ref);
    touch(e.sell_order, e.sell_ref);
}

void DepthFeed::touch(uint64_t id, const Order* o)
{
    auto ins = pending_.try_emplace(id);
    if (!ins.second) {
        conflated_++;
        return;
    }
    ins.first->second.order = o;
    ins.first->second.timer = timers_.after(kConflation, [this, id] { flush(id); });
}

void DepthFeed::flush(uint64_t id)
{
    auto it = pending_.find(id);
    if (it == pending_.end())
        return;
    const Order& o = *it->second.order;
    UpdateMsg m = {};
    m.order_id = id;
    m.px = o.px;
    m.shown = o.shown;
    m.open = o.open;
    m.instr = o.instr;
    m.side = uint8_t(o.side);
    m.kind = 1;
    emit(&m, sizeof m);
    updates_++;
    pending_.erase(it);
}

void DepthFeed::on_exec(const ExecReport& r)
{
    if (!is_final(r))
        return;
    pending_.erase(r.order_id);
    UpdateMsg m = {};
    m.order_id = r.order_id;
    m.instr = r.instr;
    m.side = uint8_t(r.side);
    m.kind = 2;
    emit(&m, sizeof m);
    deletes_++;
}
