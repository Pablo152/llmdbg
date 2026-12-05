// Stop and stop-limit orders waiting for their trigger price.
#pragma once

#include "events.h"
#include "id_table.h"
#include "order.h"

#include <functional>
#include <memory>
#include <vector>

class StopBook {
public:
    StopBook(size_t instruments, MdBus& md);
    StopBook(const StopBook&) = delete;
    StopBook& operator=(const StopBook&) = delete;

    // Receives each stop order whose stop price a continuous trade has
    // reached, in order of entry, after it has left the stop book.
    void on_trigger(std::function<void(Order*)> fn) { on_trigger_ = std::move(fn); }

    void add(Order* o, Price stop_px);
    // Removes a waiting stop order; false if it is not here.
    bool remove(const Order* o);
    bool contains(const Order* o) const;
    Price stop_price(const Order* o) const;

    // Takes every stop order of the instrument whose stop price is reached
    // by a trade at last_px, in order of entry.
    void take_triggered(InstrId id, Price last_px, std::vector<Order*>* out);
    // Appends the waiting orders of one instrument (or all, id < 0) in order of entry.
    void collect(InstrId id, std::vector<Order*>* out) const;

    size_t size() const;
    size_t triggered() const { return triggered_; }

private:
    struct Entry {
        Order* order;
        Price stop_px;
    };
    using Table = IdTable<Entry>;

    static IdTable<Entry>::Id key(const Order* o) { return uint32_t(o->id); }

    void on_trade(const TradeEvent& e);

    std::vector<std::unique_ptr<Table>> by_instr_;
    size_t triggered_ = 0;
    std::function<void(Order*)> on_trigger_;
    Subscription trades_;
};
