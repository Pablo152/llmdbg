// Market statistics built from the public market-data feed.
#pragma once

#include "events.h"
#include "refdata.h"
#include "timer_queue.h"

#include <vector>

struct InstrumentStats {
    InstrId id = 0;
    Price open = kNoPrice;  // opening auction price, else first trade
    Price high = kNoPrice;
    Price low = kNoPrice;
    Price last = kNoPrice;
    Price close = kNoPrice; // closing auction price, else last trade
    Qty volume = 0;
    Amount turnover = 0;
    uint32_t trades = 0;
    Qty auction_volume = 0;
    uint32_t quotes = 0;
    Price best_bid = kNoPrice;
    Price best_ask = kNoPrice;
    // Time-weighted spread in continuous trading.
    Ts spread_since = -1;
    long double spread_time_bp = 0;
    Ts spread_time = 0;
    Phase phase = Phase::Closed;

    Price vwap() const { return volume ? Price(turnover / volume) : kNoPrice; }
};

struct AuctionRecord {
    InstrId instr;
    AuctionKind kind;
    Ts call_start;
    Ts uncross;
    Price px;
    Qty volume;
    Qty surplus;
    Price trigger_px;
};

class MarketStats {
public:
    MarketStats(const RefData& ref, MdBus& md);
    MarketStats(const MarketStats&) = delete;
    MarketStats& operator=(const MarketStats&) = delete;

    const InstrumentStats& instrument(InstrId id) const { return per_[size_t(id)].s; }
    const std::vector<AuctionRecord>& auctions() const { return auctions_; }
    uint64_t trades() const { return trades_; }
    Qty volume() const { return volume_; }
    Amount turnover() const { return turnover_; }
    // Average time-weighted spread in basis points, or -1.
    double avg_spread_bp(InstrId id) const;

private:
    struct Tracker {
        InstrumentStats s;
        Subscription trades;
        Subscription quotes;
        void on_trade(const TradeEvent& e);
        void on_quote(const QuoteEvent& e);
        void close_spread_interval(Ts now);
    };

    void on_phase(const PhaseEvent& e);
    void on_auction(const AuctionEvent& e);

    const RefData& ref_;
    std::vector<Tracker> per_;
    std::vector<AuctionRecord> auctions_;
    uint64_t trades_ = 0;
    Qty volume_ = 0;
    Amount turnover_ = 0;
    Subscription all_trades_;
    Subscription phases_;
    Subscription auction_sub_;
};

// Equal-weighted price index of the group A instruments, fixed every minute
// of the trading day; base 1000 at the reference prices.
class IndexCalculator {
public:
    IndexCalculator(const RefData& ref, MdBus& md, TimerQueue& timers, Ts first_fix, Ts last_fix);
    IndexCalculator(const IndexCalculator&) = delete;
    IndexCalculator& operator=(const IndexCalculator&) = delete;

    double open() const { return open_; }
    double high() const { return high_; }
    double low() const { return low_; }
    double close() const { return close_; }
    size_t fixings() const { return fixings_; }
    size_t members() const { return last_.size(); }

private:
    void fix();
    double level() const;

    const RefData& ref_;
    TimerQueue& timers_;
    Ts last_fix_;
    std::vector<InstrId> ids_;
    std::vector<Price> base_;
    std::vector<Price> last_;
    std::vector<int> slot_; // instrument id -> position in ids_, -1 if not in the index
    double open_ = 0, high_ = 0, low_ = 0, close_ = 0;
    size_t fixings_ = 0;
    TimerHandle next_;
    Subscription trades_;
};
