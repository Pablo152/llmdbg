#include "book.h"

#include <cassert>

Level* Book::level_for(Order* o, bool create)
{
    if (o->is_market())
        return o->side == Side::Buy ? &mkt_bid_ : &mkt_ask_;
    if (o->side == Side::Buy) {
        auto it = bids_.find(o->px);
        if (it == bids_.end()) {
            if (!create)
                return nullptr;
            it = bids_.emplace(o->px, Level{}).first;
            it->second.px = o->px;
        }
        return &it->second;
    }
    auto it = asks_.find(o->px);
    if (it == asks_.end()) {
        if (!create)
            return nullptr;
        it = asks_.emplace(o->px, Level{}).first;
        it->second.px = o->px;
    }
    return &it->second;
}

void Book::insert(Order* o)
{
    Level* l = level_for(o, true);
    o->level = l;
    o->next = nullptr;
    o->prev = l->tail;
    if (l->tail)
        l->tail->next = o;
    else
        l->head = o;
    l->tail = o;
    l->count++;
    l->shown += o->shown;
    l->open += o->open;
    orders_++;
}

void Book::drop_level_if_empty(Order* o, Level* l)
{
    if (l->count != 0 || o->is_market())
        return;
    if (o->side == Side::Buy)
        bids_.erase(l->px);
    else
        asks_.erase(l->px);
}

void Book::remove(Order* o)
{
    Level* l = o->level;
    assert(l != nullptr);
    if (o->prev)
        o->prev->next = o->next;
    else
        l->head = o->next;
    if (o->next)
        o->next->prev = o->prev;
    else
        l->tail = o->prev;
    l->count--;
    l->shown -= o->shown;
    l->open -= o->open;
    o->level = nullptr;
    o->prev = o->next = nullptr;
    orders_--;
    drop_level_if_empty(o, l);
}

void Book::requeue(Order* o)
{
    Level* l = o->level;
    if (l->tail == o)
        return;
    if (o->prev)
        o->prev->next = o->next;
    else
        l->head = o->next;
    o->next->prev = o->prev;
    o->prev = l->tail;
    o->next = nullptr;
    l->tail->next = o;
    l->tail = o;
}

void Book::adjust(Order* o, Qty d_open, Qty d_shown)
{
    if (o->level) {
        o->level->open += d_open;
        o->level->shown += d_shown;
    }
}

Order* Book::best(Side s) const
{
    const Level& m = market_queue(s);
    if (m.head)
        return m.head;
    if (s == Side::Buy)
        return bids_.empty() ? nullptr : bids_.begin()->second.head;
    return asks_.empty() ? nullptr : asks_.begin()->second.head;
}

Price Book::best_price(Side s) const
{
    if (s == Side::Buy)
        return bids_.empty() ? kNoPrice : bids_.begin()->first;
    return asks_.empty() ? kNoPrice : asks_.begin()->first;
}

BookTop Book::top() const
{
    BookTop t;
    if (!bids_.empty()) {
        t.bid = bids_.begin()->first;
        t.bid_qty = bids_.begin()->second.shown;
    }
    if (!asks_.empty()) {
        t.ask = asks_.begin()->first;
        t.ask_qty = asks_.begin()->second.shown;
    }
    return t;
}

bool Book::crossed() const
{
    if (mkt_bid_.count && (mkt_ask_.count || !asks_.empty()))
        return true;
    if (mkt_ask_.count && !bids_.empty())
        return true;
    return !bids_.empty() && !asks_.empty() && bids_.begin()->first >= asks_.begin()->first;
}

void Book::for_each(Side s, const std::function<void(Order*)>& fn) const
{
    for (Order* o = market_queue(s).head; o; o = o->next)
        fn(o);
    for_each_level(s, [&](const Level& l) {
        for (Order* o = l.head; o; o = o->next)
            fn(o);
    });
}

void Book::for_each_level(Side s, const std::function<void(const Level&)>& fn) const
{
    if (s == Side::Buy) {
        for (const auto& kv : bids_)
            fn(kv.second);
    } else {
        for (const auto& kv : asks_)
            fn(kv.second);
    }
}

void Book::collect(std::vector<Order*>* out) const
{
    for_each(Side::Buy, [&](Order* o) { out->push_back(o); });
    for_each(Side::Sell, [&](Order* o) { out->push_back(o); });
}
