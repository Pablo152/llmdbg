// Events published by the engine: market data and execution reports.
#pragma once

#include "book.h"
#include "clock.h"
#include "fixed.h"
#include "refdata.h"
#include "signal.h"
#include "types.h"

#include <memory>

enum class Phase : uint8_t { Closed, PreOpen, Continuous, VolatilityAuction, ClosingAuction, PostClose };
enum class AuctionKind : uint8_t { Opening, Volatility, Closing };

const char* phase_name(Phase p);
const char* auction_kind_name(AuctionKind k);
inline bool is_call_phase(Phase p)
{
    return p == Phase::PreOpen || p == Phase::VolatilityAuction || p == Phase::ClosingAuction;
}

struct TradeEvent {
    uint64_t id = 0;
    InstrId instr = 0;
    Ts ts = 0;
    Price px = 0;
    Qty qty = 0;
    MemberId buyer = 0;
    MemberId seller = 0;
    uint64_t buy_order = 0;
    uint64_t sell_order = 0;
    bool auction = false;
    Side aggressor = Side::Buy; // continuous trades only
    // The orders behind the trade, for in-process listeners (see Order
    // lifetime below).
    const Order* buy_ref = nullptr;
    const Order* sell_ref = nullptr;
};

struct QuoteEvent {
    InstrId instr = 0;
    Ts ts = 0;
    BookTop top;
};

struct PhaseEvent {
    InstrId instr = 0;
    Ts ts = 0;
    Phase from = Phase::Closed;
    Phase to = Phase::Closed;
};

struct AuctionEvent {
    InstrId instr = 0;
    AuctionKind kind = AuctionKind::Opening;
    Ts call_start = 0;
    Ts ts = 0;         // uncross time
    Price px = kNoPrice;
    Qty volume = 0;
    Qty surplus = 0;   // positive: buy surplus
    Price trigger_px = kNoPrice; // volatility auctions: the price that triggered it
};

// Market data, per instrument, plus an all-instruments channel.
class MdBus {
public:
    explicit MdBus(size_t instruments);
    MdBus(const MdBus&) = delete;
    MdBus& operator=(const MdBus&) = delete;

    Subscription on_trade(InstrId id, std::function<void(const TradeEvent&)> fn);
    Subscription on_any_trade(std::function<void(const TradeEvent&)> fn);
    Subscription on_quote(InstrId id, std::function<void(const QuoteEvent&)> fn);
    Subscription on_phase(std::function<void(const PhaseEvent&)> fn);
    Subscription on_auction(std::function<void(const AuctionEvent&)> fn);

    void publish(const TradeEvent& e);
    void publish(const QuoteEvent& e);
    void publish(const PhaseEvent& e);
    void publish(const AuctionEvent& e);

    uint64_t trades_published() const { return any_trade_.emitted(); }
    uint64_t quotes_published() const { return quotes_published_; }

private:
    struct Channel {
        Signal<const TradeEvent&> trades;
        Signal<const QuoteEvent&> quotes;
    };
    size_t n_;
    std::unique_ptr<Channel[]> ch_;
    Signal<const TradeEvent&> any_trade_;
    Signal<const PhaseEvent&> phase_;
    Signal<const AuctionEvent&> auction_;
    uint64_t quotes_published_ = 0;
};

enum class ExecType : uint8_t { Accepted, Rejected, Fill, Cancelled, Expired, Amended, AmendRejected, CancelRejected, Triggered };

const char* exec_type_name(ExecType t);

struct ExecReport {
    ExecType type = ExecType::Accepted;
    Ts ts = 0;
    SessionId session = 0;
    MemberId member = 0;
    InstrId instr = -1;
    uint64_t order_id = 0;
    uint64_t clid = 0;
    Side side = Side::Buy;
    Price px = kNoPrice;  // limit price, or fill price for fills
    Qty qty = 0;          // fill quantity, or order quantity
    Qty open = 0;         // remaining open quantity after this event
    Qty prev_open = 0;    // open quantity before this event (amend, cancel, expiry)
    Price prev_px = kNoPrice; // limit price before an amendment
    Reason reason = Reason::None;
    bool auction = false; // fills in an uncross
    const Order* ref = nullptr; // the order itself; null for refused requests
};

// Order lifetime for listeners: an order seen in a trade or an execution
// report may be kept (as const Order*) and read later, from timers too,
// until its final report has been seen: a fill that leaves nothing open, a
// cancellation or an expiry. The engine destroys an order only after every
// listener has seen that final report (Engine::publish).
inline bool is_final(const ExecReport& r)
{
    return (r.type == ExecType::Fill && r.open == 0) || r.type == ExecType::Cancelled ||
           r.type == ExecType::Expired;
}

using ExecBus = Signal<const ExecReport&>;
