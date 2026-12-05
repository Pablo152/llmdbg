// Price-time order book of one instrument.
//
// Limit orders sit in per-price FIFO levels; market orders (which only
// rest during call phases) sit in a separate FIFO per side that ranks
// ahead of every price. The book does not match; the engine and the
// auction module walk it.
#pragma once

#include "order.h"

#include <functional>
#include <map>

struct Level {
    Price px = kNoPrice;
    Order* head = nullptr;
    Order* tail = nullptr;
    Qty shown = 0; // displayed quantity
    Qty open = 0;  // displayed and hidden quantity
    uint32_t count = 0;
};

struct BookTop {
    Price bid = kNoPrice;
    Price ask = kNoPrice;
    Qty bid_qty = 0;
    Qty ask_qty = 0;
    bool operator==(const BookTop& o) const
    {
        return bid == o.bid && ask == o.ask && bid_qty == o.bid_qty && ask_qty == o.ask_qty;
    }
    bool operator!=(const BookTop& o) const { return !(*this == o); }
};

class Book {
public:
    explicit Book(const Instrument& in) : instr_(&in) {}
    Book(const Book&) = delete;
    Book& operator=(const Book&) = delete;

    const Instrument& instrument() const { return *instr_; }

    // Appends o at the back of its price level (or the market queue).
    void insert(Order* o);
    // Unlinks o from the book.
    void remove(Order* o);
    // Moves o to the back of its level, e.g. after an iceberg refresh.
    void requeue(Order* o);
    // Adjusts level totals after o->open / o->shown changed by the deltas.
    void adjust(Order* o, Qty d_open, Qty d_shown);

    // First order in priority on a side (market queue first), or null.
    Order* best(Side s) const;
    // Best limit price on a side, ignoring market orders.
    Price best_price(Side s) const;
    BookTop top() const;
    bool crossed() const;

    size_t orders() const { return orders_; }
    bool empty() const { return orders_ == 0; }

    // Visits orders of one side in priority order (market queue, then
    // prices from best to worst). The visitor must not modify the book.
    void for_each(Side s, const std::function<void(Order*)>& fn) const;
    // Visits levels of one side from best to worst, excluding the market queue.
    void for_each_level(Side s, const std::function<void(const Level&)>& fn) const;
    const Level& market_queue(Side s) const { return s == Side::Buy ? mkt_bid_ : mkt_ask_; }

    // Collects every order of the book (for mass operations), in priority order per side.
    void collect(std::vector<Order*>* out) const;

private:
    Level* level_for(Order* o, bool create);
    void drop_level_if_empty(Order* o, Level* l);

    const Instrument* instr_;
    std::map<Price, Level, std::greater<Price>> bids_;
    std::map<Price, Level> asks_;
    Level mkt_bid_;
    Level mkt_ask_;
    size_t orders_ = 0;
};
