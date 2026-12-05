#include "surveillance.h"

Surveillance::Surveillance(const RefData& ref, MdBus& md, ExecBus& exec, TimerQueue& timers)
    : ref_(ref), timers_(timers)
{
    trades_ = md.on_any_trade([this](const TradeEvent& e) { on_trade(e); });
    execs_ = exec.connect([this](const ExecReport& r) { on_exec(r); });
}

void Surveillance::on_trade(const TradeEvent& e)
{
    // Auction prints are not a continuous-trading pattern.
    if (e.auction)
        return;
    watch(e.buy_order, e.buy_ref, e);
    watch(e.sell_order, e.sell_ref, e);
}

void Surveillance::watch(uint64_t order_id, const Order* o, const TradeEvent& e)
{
    auto ins = open_.try_emplace(order_id);
    Watch& w = ins.first->second;
    if (ins.second) {
        w.order_id = order_id;
        w.order = o;
        w.instr = e.instr;
        w.timer = timers_.after(kWatch, [this, &w] { lapse(w); });
        watched_++;
    }
    w.filled += e.qty;
}

void Surveillance::on_exec(const ExecReport& r)
{
    if (!is_final(r))
        return;
    auto it = open_.find(r.order_id);
    if (it == open_.end())
        return;
    const Watch& w = it->second;
    if (r.type == ExecType::Cancelled && (r.reason == Reason::ClientCancel || r.reason == Reason::MassCancel))
        alerts_.push_back(SurveillanceAlert{r.ts, w.order->member, w.instr, r.order_id, w.filled, r.prev_open,
                                            r.ts - w.order->entered});
    open_.erase(it);
}

void Surveillance::lapse(Watch& w)
{
    lapsed_++;
    lapsed_qty_ += w.filled;
    resting_qty_ += w.order->open;
    open_.erase(w.order_id);
}
