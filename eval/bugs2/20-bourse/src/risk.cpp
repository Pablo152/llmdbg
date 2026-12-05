#include "risk.h"

RiskControl::RiskControl(const RefData& ref, ExecBus& exec, TimerQueue& timers)
    : ref_(ref), members_(ref.members().size()), timers_(timers)
{
    for (auto& m : members_)
        m.positions.resize(ref_.instruments().size());
    exec_sub_ = exec.connect([this](const ExecReport& r) { on_exec(r); });
}

Reason RiskControl::check(InstrId instr, MemberId member, Price px, Qty qty, Price ref_px) const
{
    const Instrument& in = ref_.instrument(instr);
    const Member& m = ref_.member(member);
    if (qty > in.max_order_qty)
        return Reason::MaxQuantity;
    if (notional(valuation_price(px, ref_px), qty) > m.max_order_value)
        return Reason::MaxValue;
    if (px != kNoPrice && !within_band(px, ref_px, kCollarBp))
        return Reason::PriceCollar;
    return Reason::None;
}

Reason RiskControl::check_credit(MemberId m, Amount added)
{
    MemberRisk& mr = members_[m];
    if (added > 0 && mr.open_value + added > ref_.member(m).credit_limit) {
        mr.credit_rejects++;
        return Reason::CreditLimit;
    }
    return Reason::None;
}

void RiskControl::release(uint64_t order_id, Qty qty)
{
    auto it = orders_.find(order_id);
    if (it == orders_.end())
        return;
    Exposure& e = it->second;
    if (qty > e.open)
        qty = e.open;
    members_[e.member].open_value -= notional(e.valuation, qty);
    e.open -= qty;
    if (e.open == 0)
        orders_.erase(it);
}

void RiskControl::review(uint64_t order_id)
{
    auto it = reviews_.find(order_id);
    if (it == reviews_.end())
        return;
    const Order& o = *it->second.order;
    reviewed_++;
    if (o.open > 0) {
        review_open_++;
        review_value_ += notional(o.px == kNoPrice ? orders_.at(order_id).valuation : o.px, o.open);
    }
    reviews_.erase(it);
}

void RiskControl::on_exec(const ExecReport& r)
{
    if (is_final(r) && reviews_.erase(r.order_id) != 0)
        reviewed_++;
    switch (r.type) {
    case ExecType::Accepted: {
        Price v = r.px;
        auto pv = pending_valuation_.find(r.order_id);
        if (pv != pending_valuation_.end()) {
            v = pv->second;
            pending_valuation_.erase(pv);
        }
        orders_[r.order_id] = Exposure{r.member, v, r.open};
        MemberRisk& mr = members_[r.member];
        mr.open_value += notional(v, r.open);
        if (mr.open_value > mr.peak_open_value)
            mr.peak_open_value = mr.open_value;
        if (r.ref != nullptr && 25 * notional(v, r.open) >= ref_.member(r.member).max_order_value) {
            Review& rv = reviews_[r.order_id];
            rv.order = r.ref;
            const uint64_t id = r.order_id;
            rv.timer = timers_.after(kReview, [this, id] { review(id); });
        }
        break;
    }
    case ExecType::Fill: {
        release(r.order_id, r.qty);
        Position& p = members_[r.member].positions[size_t(r.instr)];
        if (r.side == Side::Buy) {
            p.bought += r.qty;
            p.buy_value += notional(r.px, r.qty);
        } else {
            p.sold += r.qty;
            p.sell_value += notional(r.px, r.qty);
        }
        break;
    }
    case ExecType::Cancelled:
    case ExecType::Expired:
        release(r.order_id, r.prev_open);
        break;
    case ExecType::Amended: {
        auto it = orders_.find(r.order_id);
        if (it == orders_.end())
            break;
        Exposure& e = it->second;
        MemberRisk& mr = members_[e.member];
        mr.open_value -= notional(e.valuation, e.open);
        if (r.px != kNoPrice)
            e.valuation = r.px;
        e.open = r.open;
        mr.open_value += notional(e.valuation, e.open);
        if (mr.open_value > mr.peak_open_value)
            mr.peak_open_value = mr.open_value;
        if (e.open == 0)
            orders_.erase(it);
        break;
    }
    case ExecType::Rejected:
        pending_valuation_.erase(r.order_id);
        break;
    default:
        break;
    }
}

Amount RiskControl::total_open_value() const
{
    Amount t = 0;
    for (auto& m : members_)
        t += m.open_value;
    return t;
}
