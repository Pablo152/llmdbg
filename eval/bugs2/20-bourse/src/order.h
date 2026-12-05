// A live order of the matching engine.
#pragma once

#include "clock.h"
#include "fixed.h"
#include "refdata.h"
#include "timer_queue.h"
#include "types.h"

struct Level;

struct Order {
    uint64_t id = 0;   // exchange order id
    uint64_t clid = 0; // client order id, unique per member
    MemberId member = 0;
    SessionId session = 0;
    InstrId instr = 0;
    Side side = Side::Buy;
    OrdType type = OrdType::Limit;
    Tif tif = Tif::Day;
    OrderState state = OrderState::New;
    char capacity = 'A'; // A agency, P principal, M market making

    Price px = kNoPrice; // limit price, kNoPrice for market orders
    Qty qty = 0;         // quantity as entered or last amended
    Qty open = 0;        // not yet executed
    Qty peak = 0;        // iceberg peak size, 0 if fully displayed
    Qty shown = 0;       // displayed part of open
    Qty executed = 0;
    Amount exec_value = 0;

    Ts entered = 0;
    Ts expire = 0;     // GTT only
    uint64_t prio = 0; // time priority within the price level

    Level* level = nullptr;
    Order* prev = nullptr;
    Order* next = nullptr;

    TimerHandle expiry; // GTT expiry while the order rests

    bool is_market() const { return px == kNoPrice; }
    bool is_iceberg() const { return peak > 0; }
    bool done() const { return state != OrderState::New && state != OrderState::Resting; }
};

// Key for the (member, client order id) index.
inline uint64_t order_key(MemberId member, uint64_t clid)
{
    return (uint64_t(member) << 44) ^ clid;
}
