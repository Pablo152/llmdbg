#include "stats.h"

void MarketStats::Tracker::on_trade(const TradeEvent& e)
{
    if (s.open == kNoPrice)
        s.open = e.px;
    if (s.high == kNoPrice || e.px > s.high)
        s.high = e.px;
    if (s.low == kNoPrice || e.px < s.low)
        s.low = e.px;
    s.last = e.px;
    s.volume += e.qty;
    s.turnover += notional(e.px, e.qty);
    s.trades++;
    if (e.auction)
        s.auction_volume += e.qty;
}

void MarketStats::Tracker::close_spread_interval(Ts now)
{
    if (s.spread_since >= 0 && s.best_bid != kNoPrice && s.best_ask != kNoPrice && s.best_ask > s.best_bid) {
        Ts dt = now - s.spread_since;
        Price mid2 = s.best_bid + s.best_ask;
        long double bp = (long double)(s.best_ask - s.best_bid) * 20000.0L / (long double)mid2;
        s.spread_time_bp += bp * (long double)dt;
        s.spread_time += dt;
    }
    s.spread_since = s.phase == Phase::Continuous ? now : -1;
}

void MarketStats::Tracker::on_quote(const QuoteEvent& e)
{
    close_spread_interval(e.ts);
    s.best_bid = e.top.bid;
    s.best_ask = e.top.ask;
    s.quotes++;
}

MarketStats::MarketStats(const RefData& ref, MdBus& md) : ref_(ref), per_(ref.instruments().size())
{
    for (const Instrument& in : ref_.instruments()) {
        Tracker& t = per_[size_t(in.id)];
        t.s.id = in.id;
        t.trades = md.on_trade(in.id, [&t](const TradeEvent& e) { t.on_trade(e); });
        t.quotes = md.on_quote(in.id, [&t](const QuoteEvent& e) { t.on_quote(e); });
    }
    all_trades_ = md.on_any_trade([this](const TradeEvent& e) {
        trades_++;
        volume_ += e.qty;
        turnover_ += notional(e.px, e.qty);
    });
    phases_ = md.on_phase([this](const PhaseEvent& e) { on_phase(e); });
    auction_sub_ = md.on_auction([this](const AuctionEvent& e) { on_auction(e); });
}

void MarketStats::on_phase(const PhaseEvent& e)
{
    Tracker& t = per_[size_t(e.instr)];
    t.close_spread_interval(e.ts);
    t.s.phase = e.to;
    if (e.to == Phase::Continuous)
        t.s.spread_since = e.ts;
}

void MarketStats::on_auction(const AuctionEvent& e)
{
    auctions_.push_back(AuctionRecord{e.instr, e.kind, e.call_start, e.ts, e.px, e.volume, e.surplus, e.trigger_px});
    InstrumentStats& s = per_[size_t(e.instr)].s;
    if (e.volume == 0)
        return;
    if (e.kind == AuctionKind::Opening)
        s.open = e.px;
    if (e.kind == AuctionKind::Closing)
        s.close = e.px;
}

double MarketStats::avg_spread_bp(InstrId id) const
{
    const InstrumentStats& s = per_[size_t(id)].s;
    if (s.spread_time == 0)
        return -1;
    return double(s.spread_time_bp / (long double)s.spread_time);
}

IndexCalculator::IndexCalculator(const RefData& ref, MdBus& md, TimerQueue& timers, Ts first_fix, Ts last_fix)
    : ref_(ref), timers_(timers), last_fix_(last_fix), slot_(ref.instruments().size(), -1)
{
    for (const Instrument& in : ref_.instruments()) {
        if (in.group != 'A')
            continue;
        slot_[size_t(in.id)] = int(ids_.size());
        ids_.push_back(in.id);
        base_.push_back(in.ref_price);
        last_.push_back(in.ref_price);
    }
    trades_ = md.on_any_trade([this](const TradeEvent& e) {
        int k = slot_[size_t(e.instr)];
        if (k >= 0)
            last_[size_t(k)] = e.px;
    });
    next_ = timers_.at(first_fix, [this] { fix(); });
}

double IndexCalculator::level() const
{
    if (ids_.empty())
        return 0;
    double sum = 0;
    for (size_t i = 0; i < ids_.size(); i++)
        sum += double(last_[i]) / double(base_[i]);
    return 1000.0 * sum / double(ids_.size());
}

void IndexCalculator::fix()
{
    double v = level();
    if (fixings_ == 0) {
        open_ = high_ = low_ = v;
    } else {
        if (v > high_)
            high_ = v;
        if (v < low_)
            low_ = v;
    }
    close_ = v;
    fixings_++;
    if (timers_.now() + kMinute <= last_fix_)
        next_ = timers_.at(timers_.now() + kMinute, [this] { fix(); });
}
