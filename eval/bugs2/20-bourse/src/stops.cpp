#include "stops.h"

#include <algorithm>

StopBook::StopBook(size_t instruments, MdBus& md)
{
    for (size_t i = 0; i < instruments; i++)
        by_instr_.push_back(std::make_unique<Table>(64));
    trades_ = md.on_any_trade([this](const TradeEvent& e) { on_trade(e); });
}

void StopBook::on_trade(const TradeEvent& e)
{
    // Auction prices do not trigger stops.
    if (e.auction || by_instr_[size_t(e.instr)]->empty())
        return;
    std::vector<Order*> hit;
    take_triggered(e.instr, e.px, &hit);
    for (Order* o : hit)
        on_trigger_(o);
}

void StopBook::add(Order* o, Price stop_px)
{
    by_instr_[size_t(o->instr)]->add(key(o), Entry{o, stop_px});
}

bool StopBook::remove(const Order* o)
{
    return by_instr_[size_t(o->instr)]->remove(key(o));
}

bool StopBook::contains(const Order* o) const
{
    return by_instr_[size_t(o->instr)]->contains(key(o));
}

Price StopBook::stop_price(const Order* o) const
{
    const Entry* e = by_instr_[size_t(o->instr)]->find(key(o));
    return e ? e->stop_px : kNoPrice;
}

static bool by_id(const Order* a, const Order* b)
{
    return a->id < b->id;
}

void StopBook::take_triggered(InstrId id, Price last_px, std::vector<Order*>* out)
{
    Table& t = *by_instr_[size_t(id)];
    size_t first = out->size();
    for (const Entry& e : t) {
        bool hit = e.order->side == Side::Buy ? last_px >= e.stop_px : last_px <= e.stop_px;
        if (hit)
            out->push_back(e.order);
    }
    std::sort(out->begin() + long(first), out->end(), by_id);
    for (size_t i = first; i < out->size(); i++)
        t.remove(key((*out)[i]));
    triggered_ += out->size() - first;
}

void StopBook::collect(InstrId id, std::vector<Order*>* out) const
{
    size_t first = out->size();
    for (size_t i = 0; i < by_instr_.size(); i++) {
        if (id >= 0 && size_t(id) != i)
            continue;
        for (const Entry& e : *by_instr_[i])
            out->push_back(e.order);
    }
    std::sort(out->begin() + long(first), out->end(), by_id);
}

size_t StopBook::size() const
{
    size_t n = 0;
    for (auto& t : by_instr_)
        n += t->size();
    return n;
}
