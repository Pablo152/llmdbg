// The matching engine: order entry, continuous matching, auctions,
// stop orders and order expiry.
#pragma once

#include "auction.h"
#include "book.h"
#include "events.h"
#include "msg.h"
#include "phases.h"
#include "risk.h"
#include "slab_pool.h"
#include "stops.h"
#include "timer_queue.h"

#include <map>
#include <memory>
#include <unordered_map>
#include <unordered_set>
#include <vector>

struct EngineCounters {
    uint64_t new_orders = 0;
    uint64_t accepted = 0;
    uint64_t rejected = 0;
    uint64_t amends = 0;
    uint64_t amend_rejects = 0;
    uint64_t cancels = 0;
    uint64_t cancel_rejects = 0;
    uint64_t mass_cancels = 0;
    uint64_t trades = 0;
    uint64_t fills = 0;
    uint64_t expired = 0;
    uint64_t iceberg_refreshes = 0;
    uint64_t stops_triggered = 0;
    uint64_t carried = 0;
    uint64_t by_reason[size_t(Reason::Count)] = {};
};

struct MemberActivity {
    uint64_t accepted = 0;
    uint64_t rejected = 0;
    uint64_t fills = 0;
    uint64_t cancelled = 0;      // by the client
    uint64_t cod_cancelled = 0;  // cancel on disconnect
    uint64_t exchange_ended = 0; // expired, IOC/market remainders, self-trade prevention
    uint64_t carried = 0;        // GTC orders open at the end of the day
};

class Engine final : public AuctionHooks {
public:
    Engine(const RefData& ref, TimerQueue& timers, MdBus& md, ExecBus& exec);
    ~Engine();
    Engine(const Engine&) = delete;
    Engine& operator=(const Engine&) = delete;

    void start() { phases_.start(); }

    // Order entry for messages the gateway has admitted.
    void new_order(const Msg& m);
    void amend_order(const Msg& m);
    void cancel_order(const Msg& m);
    void mass_cancel(const Msg& m);
    // Cancels every open order entered through the session; returns how many.
    size_t cancel_session_orders(SessionId sid);

    // AuctionHooks
    void begin_call(InstrId id, Phase phase) override;
    void uncross(InstrId id, AuctionKind kind, Ts call_start, Price trigger_px) override;
    void end_of_day() override;

    Phase phase(InstrId id) const { return phases_.phase(id); }
    size_t interruptions(InstrId id) const { return phases_.interruptions(id); }
    const Book& book(InstrId id) const { return *books_[size_t(id)]; }
    const RiskControl& risk() const { return risk_; }
    const EngineCounters& counters() const { return n_; }
    const MemberActivity& activity(MemberId m) const { return activity_[m]; }
    size_t live_orders() const { return live_.size(); }
    size_t peak_orders() const { return pool_.peak(); }
    size_t waiting_stops() const { return stops_.size(); }
    // Open quantity of the GTC orders carried to the next day.
    Qty carried_qty(InstrId id, Side s) const;

private:
    struct InstrState {
        Price last_px = kNoPrice;    // last trade
        Price static_ref = kNoPrice; // last auction price, else previous close
        BookTop published;
    };

    // What one matching step produced. Market data goes out first, then the
    // execution reports; orders that left the book in the step are
    // destroyed after both.
    struct Batch {
        std::vector<TradeEvent> trades;
        std::vector<ExecReport> reports;
        std::vector<Order*> released;
    };

    Book& book_of(InstrId id) { return *books_[size_t(id)]; }
    Price reference_price(InstrId id) const;
    bool in_bands(InstrId id, Price px) const;

    ExecReport make_report(ExecType t, const Order* o, Reason r = Reason::None) const;
    void reject(const Msg& m, MemberId member, ExecType t, Reason r);
    void emit(const ExecReport& r);

    void enter(Order* o);
    void rest(Order* o);
    void match(Order* o, Batch& b);
    bool fok_fillable(const Order* o) const;
    void execute(Order* buy, Order* sell, Qty q, Price px, bool auction, Side aggressor, Batch& b);
    void apply_fill(Order* o, Qty q, Price px);
    void settle(Order* o, Batch& b);
    void end_order(Order* o, OrderState st, Reason r, Batch& b);
    void finish(Order* o, OrderState st, Reason r);
    void publish(Batch& b);
    void release(Order* o);
    void expire(Order* o);
    void enter_triggered(uint64_t id);
    void publish_top(InstrId id);
    void cancel_where(const std::function<bool(const Order*)>& pred, Reason r);

    const RefData& ref_;
    TimerQueue& timers_;
    MdBus& md_;
    ExecBus& exec_;
    PhaseController phases_;
    RiskControl risk_;
    StopBook stops_;
    SlabPool<Order> pool_;
    std::vector<std::unique_ptr<Book>> books_;
    std::vector<InstrState> st_;
    std::map<uint64_t, Order*> live_;              // by exchange order id
    std::unordered_map<uint64_t, Order*> by_key_;  // by (member, client order id)
    std::unordered_set<uint64_t> used_keys_;
    std::vector<MemberActivity> activity_;
    EngineCounters n_;
    uint64_t next_order_id_ = 1;
    uint64_t next_prio_ = 1;
    uint64_t next_trade_id_ = 1;
};
