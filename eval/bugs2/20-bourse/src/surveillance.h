// Post-trade surveillance: fill-and-cancel patterns.
//
// An order that trades is watched for kWatch of simulated time. If its
// member cancels the rest of it within that time, the pattern is reported as
// an alert (a common layering signal); watches that end without a cancel
// are counted with the quantity filled during them and the quantity still
// open. A watch keeps the order (see "Order lifetime" in events.h).
#pragma once

#include "events.h"
#include "order.h"
#include "refdata.h"
#include "timer_queue.h"

#include <unordered_map>
#include <vector>

struct SurveillanceAlert {
    Ts ts;
    MemberId member;
    InstrId instr;
    uint64_t order_id;
    Qty filled;    // during the watch
    Qty cancelled; // quantity pulled
    Ts on_book;    // from entry to the cancel
};

class Surveillance {
public:
    static constexpr Ts kWatch = 1 * kSecond;

    Surveillance(const RefData& ref, MdBus& md, ExecBus& exec, TimerQueue& timers);
    Surveillance(const Surveillance&) = delete;
    Surveillance& operator=(const Surveillance&) = delete;

    const std::vector<SurveillanceAlert>& alerts() const { return alerts_; }
    uint64_t watched() const { return watched_; }
    uint64_t lapsed() const { return lapsed_; }
    Qty lapsed_qty() const { return lapsed_qty_; }
    Qty resting_qty() const { return resting_qty_; }
    size_t open_watches() const { return open_.size(); }

private:
    struct Watch {
        uint64_t order_id = 0;
        const Order* order = nullptr;
        InstrId instr = 0;
        Qty filled = 0;
        TimerHandle timer;
    };

    void on_trade(const TradeEvent& e);
    void watch(uint64_t order_id, const Order* o, const TradeEvent& e);
    void on_exec(const ExecReport& r);
    void lapse(Watch& w);

    const RefData& ref_;
    TimerQueue& timers_;
    std::unordered_map<uint64_t, Watch> open_; // by order id
    std::vector<SurveillanceAlert> alerts_;
    uint64_t watched_ = 0;
    uint64_t lapsed_ = 0;
    Qty lapsed_qty_ = 0;
    Qty resting_qty_ = 0;
    Subscription trades_;
    Subscription execs_;
};
