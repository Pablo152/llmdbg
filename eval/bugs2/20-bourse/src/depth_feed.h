// Order-by-order market data for member front ends.
//
// An order that trades is republished with its remaining displayed and open
// quantity, conflated to at most one update per order every kConflation of
// simulated time; its final report publishes a delete instead. A pending
// update keeps the order (see "Order lifetime" in events.h).
#pragma once

#include "events.h"
#include "order.h"
#include "timer_queue.h"

#include <unordered_map>

class DepthFeed {
public:
    static constexpr Ts kConflation = 100 * kMilli;

    DepthFeed(MdBus& md, ExecBus& exec, TimerQueue& timers);
    DepthFeed(const DepthFeed&) = delete;
    DepthFeed& operator=(const DepthFeed&) = delete;

    uint64_t updates() const { return updates_; }
    uint64_t deletes() const { return deletes_; }
    uint64_t conflated() const { return conflated_; }
    // CRC-32 of the published messages, in publication order.
    uint32_t digest() const { return crc_; }

private:
    struct Pending {
        const Order* order = nullptr;
        TimerHandle timer;
    };

    void on_trade(const TradeEvent& e);
    void touch(uint64_t id, const Order* o);
    void on_exec(const ExecReport& r);
    void flush(uint64_t id);
    void emit(const void* msg, size_t n);

    TimerQueue& timers_;
    std::unordered_map<uint64_t, Pending> pending_; // by order id
    uint64_t updates_ = 0;
    uint64_t deletes_ = 0;
    uint64_t conflated_ = 0;
    uint32_t crc_ = 0;
    Subscription trades_;
    Subscription execs_;
};
