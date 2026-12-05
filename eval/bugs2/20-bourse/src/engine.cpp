#include "engine.h"

#include "ticks.h"

#include <algorithm>

Engine::Engine(const RefData& ref, TimerQueue& timers, MdBus& md, ExecBus& exec)
    : ref_(ref), timers_(timers), md_(md), exec_(exec), phases_(ref, timers, md, *this), risk_(ref, exec, timers),
      stops_(ref.instruments().size(), md), st_(ref.instruments().size()), activity_(ref.members().size())
{
    for (const Instrument& in : ref_.instruments()) {
        books_.push_back(std::make_unique<Book>(in));
        st_[size_t(in.id)].static_ref = in.ref_price;
    }
    stops_.on_trigger([this](Order* o) {
        timers_.post(timers_.now(), [this, id = o->id] { enter_triggered(id); });
    });
}

Engine::~Engine()
{
    for (auto& kv : live_)
        pool_.destroy(kv.second);
}

Price Engine::reference_price(InstrId id) const
{
    const InstrState& st = st_[size_t(id)];
    return st.last_px != kNoPrice ? st.last_px : ref_.instrument(id).ref_price;
}

bool Engine::in_bands(InstrId id, Price px) const
{
    const Instrument& in = ref_.instrument(id);
    const InstrState& st = st_[size_t(id)];
    if (!within_band(px, reference_price(id), in.dynamic_band_bp))
        return false;
    return within_band(px, st.static_ref, in.static_band_bp);
}

Qty Engine::carried_qty(InstrId id, Side s) const
{
    Qty q = 0;
    for (const auto& kv : live_) {
        const Order* o = kv.second;
        if (o->instr == id && o->side == s && o->tif == Tif::Gtc)
            q += o->open;
    }
    return q;
}

ExecReport Engine::make_report(ExecType t, const Order* o, Reason r) const
{
    ExecReport e;
    e.type = t;
    e.ts = timers_.now();
    e.session = o->session;
    e.member = o->member;
    e.instr = o->instr;
    e.order_id = o->id;
    e.clid = o->clid;
    e.side = o->side;
    e.px = o->px;
    e.qty = o->qty;
    e.open = o->open;
    e.prev_open = o->open;
    e.reason = r;
    e.ref = o;
    return e;
}

void Engine::emit(const ExecReport& r)
{
    MemberActivity& a = activity_[r.member];
    switch (r.type) {
    case ExecType::Accepted:
        n_.accepted++;
        a.accepted++;
        break;
    case ExecType::Rejected:
        n_.rejected++;
        n_.by_reason[size_t(r.reason)]++;
        a.rejected++;
        break;
    case ExecType::Fill:
        n_.fills++;
        a.fills++;
        break;
    case ExecType::Cancelled:
    case ExecType::Expired:
        n_.by_reason[size_t(r.reason)]++;
        if (r.reason == Reason::ClientCancel || r.reason == Reason::MassCancel)
            a.cancelled++;
        else if (r.reason == Reason::CancelOnDisconnect)
            a.cod_cancelled++;
        else
            a.exchange_ended++;
        if (r.type == ExecType::Expired)
            n_.expired++;
        break;
    case ExecType::Amended:
        n_.amends++;
        break;
    case ExecType::AmendRejected:
        n_.amend_rejects++;
        n_.by_reason[size_t(r.reason)]++;
        break;
    case ExecType::CancelRejected:
        n_.cancel_rejects++;
        break;
    case ExecType::Triggered:
        n_.stops_triggered++;
        break;
    }
    exec_.emit(r);
}

void Engine::reject(const Msg& m, MemberId member, ExecType t, Reason r)
{
    ExecReport e;
    e.type = t;
    e.ts = timers_.now();
    e.session = m.session;
    e.member = member;
    e.instr = m.instr;
    e.clid = m.clid;
    e.side = m.side;
    e.px = m.px;
    e.qty = m.qty;
    e.reason = r;
    emit(e);
}

void Engine::new_order(const Msg& m)
{
    n_.new_orders++;
    const MemberId member = ref_.session(m.session).member;
    const uint64_t key = order_key(member, m.clid);
    if (!used_keys_.insert(key).second)
        return reject(m, member, ExecType::Rejected, Reason::DuplicateOrderId);

    const Instrument& in = ref_.instrument(m.instr);
    const Phase ph = phase(m.instr);
    const bool is_stop = m.ord_type == OrdType::Stop || m.ord_type == OrdType::StopLimit;
    if (ph == Phase::Closed || ph == Phase::PostClose)
        return reject(m, member, ExecType::Rejected, Reason::PhaseClosed);
    if (m.qty <= 0 || m.qty % in.lot != 0)
        return reject(m, member, ExecType::Rejected, Reason::BadQuantity);
    if (m.px != kNoPrice && !on_tick(m.px, in.liquidity_band))
        return reject(m, member, ExecType::Rejected, Reason::BadTick);
    if (m.stop_px != kNoPrice && !on_tick(m.stop_px, in.liquidity_band))
        return reject(m, member, ExecType::Rejected, Reason::BadTick);
    if (m.tif == Tif::Gtt && m.expire <= timers_.now())
        return reject(m, member, ExecType::Rejected, Reason::BadExpiry);
    if (is_stop && m.tif != Tif::Day && m.tif != Tif::Gtc)
        return reject(m, member, ExecType::Rejected, Reason::BadExpiry);
    if (m.peak > 0 && (m.peak % in.lot != 0 || m.peak >= m.qty || m.ord_type != OrdType::Limit ||
                       m.tif == Tif::Ioc || m.tif == Tif::Fok))
        return reject(m, member, ExecType::Rejected, Reason::BadQuantity);
    if (is_call_phase(ph) && (m.tif == Tif::Ioc || m.tif == Tif::Fok))
        return reject(m, member, ExecType::Rejected, Reason::NotInAuction);

    const Price ref_px = reference_price(m.instr);
    const Price limit = m.ord_type == OrdType::Limit || m.ord_type == OrdType::StopLimit ? m.px : kNoPrice;
    Reason r = risk_.check(m.instr, member, limit, m.qty, ref_px);
    if (r == Reason::None && m.ord_type == OrdType::Stop && !within_band(m.stop_px, ref_px, RiskControl::kCollarBp))
        r = Reason::PriceCollar;
    const Price valuation = RiskControl::valuation_price(limit, m.ord_type == OrdType::Stop ? m.stop_px : ref_px);
    if (r == Reason::None)
        r = risk_.check_credit(member, notional(valuation, m.qty));
    if (r != Reason::None)
        return reject(m, member, ExecType::Rejected, r);

    Order* o = pool_.create();
    o->id = next_order_id_++;
    o->clid = m.clid;
    o->member = member;
    o->session = m.session;
    o->instr = m.instr;
    o->side = m.side;
    o->type = m.ord_type;
    o->tif = m.tif;
    o->capacity = m.capacity;
    o->px = limit;
    o->qty = m.qty;
    o->open = m.qty;
    o->peak = m.peak;
    o->shown = m.peak > 0 ? m.peak : m.qty;
    o->entered = timers_.now();
    o->expire = m.tif == Tif::Gtt ? m.expire : 0;
    o->prio = next_prio_++;
    live_[o->id] = o;
    by_key_[key] = o;

    risk_.set_valuation(o->id, valuation);
    emit(make_report(ExecType::Accepted, o));
    if (is_stop) {
        o->state = OrderState::Resting;
        stops_.add(o, m.stop_px);
        return;
    }
    enter(o);
}

void Engine::enter(Order* o)
{
    const InstrId id = o->instr;
    const Phase ph = phase(id);
    Batch b;
    if (ph == Phase::Continuous) {
        if (o->tif == Tif::Fok && !fok_fillable(o)) {
            end_order(o, OrderState::Cancelled, Reason::FokNotFilled, b);
        } else {
            match(o, b);
            if (o->open == 0) {
                o->state = OrderState::Filled;
                b.released.push_back(o);
            } else if (o->tif == Tif::Ioc || o->tif == Tif::Fok) {
                end_order(o, OrderState::Cancelled, Reason::IocRemainder, b);
            } else if (phase(id) != Phase::Continuous) {
                // interrupted: the rest of the order joins the volatility auction
                rest(o);
            } else if (o->is_market()) {
                end_order(o, OrderState::Cancelled, Reason::MarketRemainder, b);
            } else {
                rest(o);
            }
        }
    } else if (is_call_phase(ph)) {
        rest(o);
    } else {
        end_order(o, OrderState::Cancelled, Reason::PhaseClosed, b);
    }
    publish(b);
    publish_top(id);
}

void Engine::rest(Order* o)
{
    // An iceberg that traded on entry shows a fresh peak.
    if (o->peak > 0 && o->shown == 0)
        o->shown = std::min(o->peak, o->open);
    o->state = OrderState::Resting;
    book_of(o->instr).insert(o);
    if (o->tif == Tif::Gtt && !o->expiry.pending())
        o->expiry = timers_.at(o->expire, [this, o] { expire(o); });
}

bool Engine::fok_fillable(const Order* o) const
{
    Qty avail = 0;
    bool stop = false;
    book(o->instr).for_each(opposite(o->side), [&](Order* r) {
        if (stop)
            return;
        if (r->px == kNoPrice) // market orders only rest in call phases
            return;
        bool crosses = o->is_market() || (o->side == Side::Buy ? r->px <= o->px : r->px >= o->px);
        if (!crosses || !in_bands(o->instr, r->px)) {
            stop = true;
            return;
        }
        if (r->member != o->member)
            avail += r->open;
        if (avail >= o->open)
            stop = true;
    });
    return avail >= o->open;
}

void Engine::match(Order* o, Batch& b)
{
    Book& book = book_of(o->instr);
    const Side other = opposite(o->side);
    while (o->open > 0) {
        Order* r = book.best(other);
        if (r == nullptr || r->is_market())
            break;
        const Price px = r->px;
        if (!o->is_market() && (o->side == Side::Buy ? px > o->px : px < o->px))
            break;
        if (!in_bands(o->instr, px)) {
            phases_.interrupt(o->instr, px);
            break;
        }
        if (r->member == o->member) {
            end_order(r, OrderState::Cancelled, Reason::SelfTrade, b);
            continue;
        }
        const Qty q = std::min(o->open, r->shown);
        if (o->side == Side::Buy)
            execute(o, r, q, px, false, o->side, b);
        else
            execute(r, o, q, px, false, o->side, b);
        settle(r, b);
    }
}

void Engine::apply_fill(Order* o, Qty q, Price px)
{
    const Qty from_shown = std::min(o->shown, q);
    o->open -= q;
    o->shown -= from_shown;
    o->executed += q;
    o->exec_value += notional(px, q);
    if (o->level != nullptr)
        book_of(o->instr).adjust(o, -q, -from_shown);
}

void Engine::execute(Order* buy, Order* sell, Qty q, Price px, bool auction, Side aggressor, Batch& b)
{
    apply_fill(buy, q, px);
    apply_fill(sell, q, px);

    TradeEvent t;
    t.id = next_trade_id_++;
    t.instr = buy->instr;
    t.ts = timers_.now();
    t.px = px;
    t.qty = q;
    t.buyer = buy->member;
    t.seller = sell->member;
    t.buy_order = buy->id;
    t.sell_order = sell->id;
    t.auction = auction;
    t.aggressor = aggressor;
    t.buy_ref = buy;
    t.sell_ref = sell;
    b.trades.push_back(t);
    n_.trades++;

    for (Order* o : {buy, sell}) {
        ExecReport r = make_report(ExecType::Fill, o);
        r.px = px;
        r.qty = q;
        r.prev_open = o->open + q;
        r.auction = auction;
        b.reports.push_back(r);
    }
    st_[size_t(buy->instr)].last_px = px;
}

void Engine::settle(Order* o, Batch& b)
{
    Book& book = book_of(o->instr);
    if (o->open == 0) {
        book.remove(o);
        o->state = OrderState::Filled;
        b.released.push_back(o);
        return;
    }
    if (o->shown == 0) {
        // Iceberg: show the next peak, which queues behind the level.
        o->shown = std::min(o->peak, o->open);
        book.adjust(o, 0, o->shown);
        o->prio = next_prio_++;
        book.requeue(o);
        n_.iceberg_refreshes++;
    }
}

void Engine::end_order(Order* o, OrderState st, Reason r, Batch& b)
{
    if (o->level != nullptr)
        book_of(o->instr).remove(o);
    else
        stops_.remove(o);
    o->state = st;
    ExecReport e = make_report(st == OrderState::Expired ? ExecType::Expired : ExecType::Cancelled, o, r);
    e.open = 0;
    b.reports.push_back(e);
    o->open = 0;
    o->shown = 0;
    b.released.push_back(o);
}

void Engine::finish(Order* o, OrderState st, Reason r)
{
    Batch b;
    end_order(o, st, r, b);
    publish(b);
}

void Engine::publish(Batch& b)
{
    for (const TradeEvent& t : b.trades)
        md_.publish(t);
    for (const ExecReport& r : b.reports)
        emit(r);
    for (Order* o : b.released)
        release(o);
}

void Engine::release(Order* o)
{
    live_.erase(o->id);
    by_key_.erase(order_key(o->member, o->clid));
    pool_.destroy(o);
}

void Engine::expire(Order* o)
{
    const InstrId id = o->instr;
    finish(o, OrderState::Expired, Reason::Expired);
    publish_top(id);
}

void Engine::enter_triggered(uint64_t id)
{
    auto it = live_.find(id);
    if (it == live_.end())
        return; // cancelled since it was triggered
    Order* o = it->second;
    o->type = o->type == OrdType::StopLimit ? OrdType::Limit : OrdType::Market;
    o->prio = next_prio_++;
    o->state = OrderState::New;
    emit(make_report(ExecType::Triggered, o));
    enter(o);
}

void Engine::publish_top(InstrId id)
{
    InstrState& st = st_[size_t(id)];
    BookTop t = book(id).top();
    if (t == st.published)
        return;
    st.published = t;
    QuoteEvent q;
    q.instr = id;
    q.ts = timers_.now();
    q.top = t;
    md_.publish(q);
}

void Engine::amend_order(const Msg& m)
{
    const MemberId member = ref_.session(m.session).member;
    auto it = by_key_.find(order_key(member, m.clid));
    if (it == by_key_.end())
        return reject(m, member, ExecType::AmendRejected, Reason::UnknownOrder);
    Order* o = it->second;
    if (o->level == nullptr || o->is_market())
        return reject(m, member, ExecType::AmendRejected, Reason::UnknownOrder);
    const Instrument& in = ref_.instrument(o->instr);
    const Phase ph = phase(o->instr);
    if (ph == Phase::Closed || ph == Phase::PostClose)
        return reject(m, member, ExecType::AmendRejected, Reason::PhaseClosed);
    if (m.qty <= o->executed || m.qty % in.lot != 0 || (o->peak > 0 && o->peak >= m.qty))
        return reject(m, member, ExecType::AmendRejected, Reason::BadQuantity);
    if (!on_tick(m.px, in.liquidity_band))
        return reject(m, member, ExecType::AmendRejected, Reason::BadTick);
    Reason r = risk_.check(o->instr, member, m.px, m.qty, reference_price(o->instr));
    const Qty new_open = m.qty - o->executed;
    if (r == Reason::None)
        r = risk_.check_credit(member, notional(m.px, new_open) - notional(o->px, o->open));
    if (r != Reason::None)
        return reject(m, member, ExecType::AmendRejected, r);

    Book& book = book_of(o->instr);
    const Qty prev_open = o->open;
    const Price prev_px = o->px;
    const InstrId id = o->instr;
    if (m.px == o->px && new_open <= o->open) {
        // Reduction keeps time priority.
        const Qty new_shown = o->peak > 0 ? std::min(o->shown, new_open) : new_open;
        book.adjust(o, new_open - o->open, new_shown - o->shown);
        o->open = new_open;
        o->shown = new_shown;
        o->qty = m.qty;
        ExecReport e = make_report(ExecType::Amended, o);
        e.prev_open = prev_open;
        e.prev_px = prev_px;
        emit(e);
        publish_top(id);
        return;
    }

    book.remove(o);
    o->px = m.px;
    o->qty = m.qty;
    o->open = new_open;
    o->shown = o->peak > 0 ? std::min(o->peak, new_open) : new_open;
    o->prio = next_prio_++;
    ExecReport e = make_report(ExecType::Amended, o);
    e.prev_open = prev_open;
    e.prev_px = prev_px;
    emit(e);
    if (ph != Phase::Continuous) {
        rest(o);
        publish_top(id);
        return;
    }
    Batch b;
    match(o, b);
    if (o->open == 0) {
        o->state = OrderState::Filled;
        b.released.push_back(o);
    } else {
        rest(o);
    }
    publish(b);
    publish_top(id);
}

void Engine::cancel_order(const Msg& m)
{
    const MemberId member = ref_.session(m.session).member;
    auto it = by_key_.find(order_key(member, m.clid));
    if (it == by_key_.end())
        return reject(m, member, ExecType::CancelRejected, Reason::UnknownOrder);
    Order* o = it->second;
    const InstrId id = o->instr;
    n_.cancels++;
    finish(o, OrderState::Cancelled, Reason::ClientCancel);
    publish_top(id);
}

void Engine::cancel_where(const std::function<bool(const Order*)>& pred, Reason r)
{
    std::vector<Order*> hit;
    for (const auto& kv : live_) {
        if (pred(kv.second))
            hit.push_back(kv.second);
    }
    if (hit.empty())
        return;
    std::vector<InstrId> touched;
    Batch b;
    for (Order* o : hit) {
        touched.push_back(o->instr);
        end_order(o, OrderState::Cancelled, r, b);
    }
    publish(b);
    std::sort(touched.begin(), touched.end());
    touched.erase(std::unique(touched.begin(), touched.end()), touched.end());
    for (InstrId id : touched)
        publish_top(id);
}

void Engine::mass_cancel(const Msg& m)
{
    const MemberId member = ref_.session(m.session).member;
    const InstrId instr = m.instr;
    n_.mass_cancels++;
    cancel_where([&](const Order* o) { return o->member == member && (instr < 0 || o->instr == instr); },
                 Reason::MassCancel);
}

size_t Engine::cancel_session_orders(SessionId sid)
{
    size_t n = 0;
    cancel_where(
        [&](const Order* o) {
            bool hit = o->session == sid;
            n += hit;
            return hit;
        },
        Reason::CancelOnDisconnect);
    return n;
}

void Engine::begin_call(InstrId id, Phase)
{
    publish_top(id);
}

void Engine::uncross(InstrId id, AuctionKind kind, Ts call_start, Price trigger_px)
{
    Book& book = book_of(id);
    const AuctionPrice ap = determine_auction_price(book, reference_price(id));
    Batch b;
    if (ap.volume > 0) {
        Qty left = ap.volume;
        while (left > 0) {
            Order* buy = book.best(Side::Buy);
            Order* sell = book.best(Side::Sell);
            if (buy == nullptr || sell == nullptr)
                break;
            const Qty q = std::min({left, buy->open, sell->open});
            execute(buy, sell, q, ap.px, true, Side::Buy, b);
            left -= q;
            settle(buy, b);
            settle(sell, b);
        }
        st_[size_t(id)].static_ref = ap.px;
    }
    // Market orders do not outlive the auction they were entered for.
    std::vector<Order*> left_over;
    for (Side s : {Side::Buy, Side::Sell}) {
        for (Order* o = book.market_queue(s).head; o != nullptr; o = o->next)
            left_over.push_back(o);
    }
    for (Order* o : left_over)
        end_order(o, OrderState::Cancelled, Reason::AuctionRemainder, b);
    publish(b);

    AuctionEvent e;
    e.instr = id;
    e.kind = kind;
    e.call_start = call_start;
    e.ts = timers_.now();
    e.px = ap.volume > 0 ? ap.px : kNoPrice;
    e.volume = ap.volume;
    e.surplus = ap.surplus;
    e.trigger_px = trigger_px;
    md_.publish(e);
    publish_top(id);
}

void Engine::end_of_day()
{
    std::vector<Order*> ending;
    for (const auto& kv : live_) {
        Order* o = kv.second;
        if (o->tif == Tif::Gtc) {
            n_.carried++;
            activity_[o->member].carried++;
        } else {
            ending.push_back(o);
        }
    }
    Batch b;
    for (Order* o : ending)
        end_order(o, OrderState::Expired, Reason::EndOfDay, b);
    publish(b);
}
