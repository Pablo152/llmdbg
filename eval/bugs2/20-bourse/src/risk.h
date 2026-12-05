// Pre-trade risk controls and per-member exposure.
#pragma once

#include "events.h"
#include "order.h"
#include "refdata.h"
#include "timer_queue.h"

#include <unordered_map>
#include <vector>

struct Position {
    Qty bought = 0;
    Qty sold = 0;
    Amount buy_value = 0;
    Amount sell_value = 0;
    Qty net() const { return bought - sold; }
};

struct MemberRisk {
    Amount open_value = 0; // value of open orders at their valuation price
    Amount peak_open_value = 0;
    size_t credit_rejects = 0;
    std::vector<Position> positions; // by instrument
};

class RiskControl {
public:
    RiskControl(const RefData& ref, ExecBus& exec, TimerQueue& timers);
    RiskControl(const RiskControl&) = delete;
    RiskControl& operator=(const RiskControl&) = delete;

    // Static checks of a new or amended order (px is kNoPrice for market
    // orders). ref_px is the price market orders are valued at and the
    // centre of the price collar.
    Reason check(InstrId instr, MemberId member, Price px, Qty qty, Price ref_px) const;
    // Credit check for an order adding value to the member's exposure.
    Reason check_credit(MemberId m, Amount added);

    // Price used to value an order in the exposure.
    static Price valuation_price(Price px, Price ref_px) { return px == kNoPrice ? ref_px : px; }
    void set_valuation(uint64_t order_id, Price px) { pending_valuation_[order_id] = px; }

    const MemberRisk& member(MemberId m) const { return members_[m]; }
    Amount total_open_value() const;
    size_t tracked_orders() const { return orders_.size(); }
    // Orders worth at least 4% of the member's maximum order value are looked
    // at again kReview after acceptance.
    uint64_t reviewed() const { return reviewed_; }
    uint64_t still_open_at_review() const { return review_open_; }
    Amount open_value_at_review() const { return review_value_; }
    static constexpr Ts kReview = 2 * kSecond;

    static constexpr int kCollarBp = 1000; // limit prices within 10% of the reference

private:
    struct Exposure {
        MemberId member;
        Price valuation;
        Qty open;
    };

    struct Review {
        const Order* order = nullptr; // see "Order lifetime" in events.h
        TimerHandle timer;
    };

    void on_exec(const ExecReport& r);
    void release(uint64_t order_id, Qty qty);
    void review(uint64_t order_id);

    const RefData& ref_;
    std::vector<MemberRisk> members_;
    std::unordered_map<uint64_t, Exposure> orders_;
    std::unordered_map<uint64_t, Price> pending_valuation_;
    TimerQueue& timers_;
    std::unordered_map<uint64_t, Review> reviews_;
    uint64_t reviewed_ = 0;
    uint64_t review_open_ = 0;
    Amount review_value_ = 0;
    Subscription exec_sub_;
};
