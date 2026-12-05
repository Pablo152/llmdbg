// Allocation feed to the clearing house.
//
// Fills of one order are conflated for up to kConflation of simulated time
// into a single allocation. The allocation goes out early with the order's
// final report, so an order's last allocation always closes it; the window
// keeps the order (see "Order lifetime" in events.h) for the fields the
// clearing house wants that are not in the trade.
#pragma once

#include "events.h"
#include "order.h"
#include "refdata.h"
#include "risk.h"
#include "timer_queue.h"

#include <cstdio>
#include <string>
#include <unordered_map>
#include <vector>

struct Allocation {
    uint64_t seq = 0;
    Ts ts = 0;
    uint64_t order_id = 0;
    uint64_t clid = 0;
    MemberId member = 0;
    SessionId session = 0;
    InstrId instr = 0;
    Side side = Side::Buy;
    char capacity = 'A';
    Qty qty = 0;
    Amount value = 0;
    uint32_t fills = 0;
};

class ClearingFeed {
public:
    static constexpr Ts kConflation = 250 * kMilli;

    ClearingFeed(const RefData& ref, MdBus& md, ExecBus& exec, TimerQueue& timers);
    ClearingFeed(const ClearingFeed&) = delete;
    ClearingFeed& operator=(const ClearingFeed&) = delete;

    // Sends whatever is still being conflated.
    void end_of_day();

    // The day's allocations in the clearing house's file layout, ordered by
    // order id and time, and the CRC-32 of that text (the control digest
    // the clearing house prints on its copy).
    std::string feed_text() const;
    uint32_t digest() const;

    const Position& cleared(MemberId m, InstrId i) const { return cleared_[m * instruments_ + size_t(i)]; }
    uint64_t allocations() const { return allocations_; }
    uint64_t fills() const { return fills_; }
    uint64_t by_capacity(char c) const;
    size_t open_windows() const { return open_.size(); }
    size_t peak_windows() const { return peak_windows_; }

private:
    struct Window {
        uint64_t order_id = 0;
        const Order* order = nullptr;
        InstrId instr = 0;
        Ts opened = 0;
        Qty qty = 0;
        Amount value = 0;
        uint32_t fills = 0;
        TimerHandle timer;
    };

    void on_trade(const TradeEvent& e);
    void add_fill(uint64_t order_id, const Order* o, InstrId instr, Qty q, Price px);
    void on_exec(const ExecReport& r);
    void send(Window& w);

    const RefData& ref_;
    TimerQueue& timers_;
    size_t instruments_;
    std::unordered_map<uint64_t, Window> open_; // by order id
    std::vector<Position> cleared_;            // member x instrument
    uint64_t allocations_ = 0;
    uint64_t fills_ = 0;
    uint64_t capacity_[3] = {};
    size_t peak_windows_ = 0;
    std::vector<Allocation> sent_;
    Subscription trades_;
    Subscription execs_;
};
