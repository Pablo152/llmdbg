#include "clearing.h"

#include "crc32.h"

#include <algorithm>

ClearingFeed::ClearingFeed(const RefData& ref, MdBus& md, ExecBus& exec, TimerQueue& timers)
    : ref_(ref), timers_(timers), instruments_(ref.instruments().size()),
      cleared_(ref.members().size() * ref.instruments().size())
{
    trades_ = md.on_any_trade([this](const TradeEvent& e) { on_trade(e); });
    execs_ = exec.connect([this](const ExecReport& r) { on_exec(r); });
}

uint64_t ClearingFeed::by_capacity(char c) const
{
    switch (c) {
    case 'A': return capacity_[0];
    case 'P': return capacity_[1];
    case 'M': return capacity_[2];
    }
    return 0;
}

void ClearingFeed::on_trade(const TradeEvent& e)
{
    add_fill(e.buy_order, e.buy_ref, e.instr, e.qty, e.px);
    add_fill(e.sell_order, e.sell_ref, e.instr, e.qty, e.px);
}

void ClearingFeed::add_fill(uint64_t order_id, const Order* o, InstrId instr, Qty q, Price px)
{
    auto ins = open_.try_emplace(order_id);
    Window& w = ins.first->second;
    if (ins.second) {
        w.order_id = order_id;
        w.order = o;
        w.instr = instr;
        w.opened = timers_.now();
        w.timer = timers_.after(kConflation, [this, &w] { send(w); });
        peak_windows_ = std::max(peak_windows_, open_.size());
    }
    w.qty += q;
    w.value += notional(px, q);
    w.fills++;
    fills_++;
}

void ClearingFeed::on_exec(const ExecReport& r)
{
    if (!is_final(r))
        return;
    auto it = open_.find(r.order_id);
    if (it != open_.end())
        send(it->second);
}

void ClearingFeed::send(Window& w)
{
    const Order& o = *w.order;
    Allocation a;
    a.seq = ++allocations_;
    a.ts = timers_.now();
    a.order_id = w.order_id;
    a.clid = o.clid;
    a.member = o.member;
    a.session = o.session;
    a.instr = w.instr;
    a.side = o.side;
    a.capacity = o.capacity;
    a.qty = w.qty;
    a.value = w.value;
    a.fills = w.fills;

    Position& p = cleared_[a.member * instruments_ + size_t(a.instr)];
    if (a.side == Side::Buy) {
        p.bought += a.qty;
        p.buy_value += a.value;
    } else {
        p.sold += a.qty;
        p.sell_value += a.value;
    }
    capacity_[a.capacity == 'P' ? 1 : a.capacity == 'M' ? 2 : 0]++;
    sent_.push_back(a);
    open_.erase(w.order_id);
}

void ClearingFeed::end_of_day()
{
    std::vector<uint64_t> ids;
    for (const auto& kv : open_)
        ids.push_back(kv.first);
    std::sort(ids.begin(), ids.end());
    for (uint64_t id : ids)
        send(open_.at(id));
}

std::string ClearingFeed::feed_text() const
{
    std::vector<const Allocation*> v;
    v.reserve(sent_.size());
    for (const Allocation& a : sent_)
        v.push_back(&a);
    std::stable_sort(v.begin(), v.end(), [](const Allocation* a, const Allocation* b) {
        if (a->order_id != b->order_id)
            return a->order_id < b->order_id;
        return a->ts < b->ts;
    });
    std::string out;
    char line[256];
    for (const Allocation* a : v) {
        std::snprintf(line, sizeof line, "%s,%llu,%llu,%s,%s,%s,%s,%c,%lld,%s,%u\n", format_time(a->ts).c_str(),
                      (unsigned long long)a->order_id, (unsigned long long)a->clid, ref_.member(a->member).code.c_str(),
                      ref_.session(a->session).name.c_str(), ref_.instrument(a->instr).symbol.c_str(),
                      a->side == Side::Buy ? "B" : "S", a->capacity, (long long)a->qty,
                      format_price(Price(a->value / a->qty)).c_str(), a->fills);
        out += line;
    }
    return out;
}

uint32_t ClearingFeed::digest() const
{
    std::string text = feed_text();
    return crc32_update(0, text.data(), text.size());
}
