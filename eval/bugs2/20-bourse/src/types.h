// Order-entry vocabulary shared by the gateway, the engine and the reports.
#pragma once

#include <cstdint>

enum class Side : uint8_t { Buy, Sell };
enum class OrdType : uint8_t { Limit, Market, Stop, StopLimit };
enum class Tif : uint8_t { Day, Gtc, Gtt, Ioc, Fok };

enum class OrderState : uint8_t { New, Resting, Filled, Cancelled, Expired, Rejected };

// Why the exchange ended an order or refused a request.
enum class Reason : uint8_t {
    None,
    ClientCancel,
    MassCancel,
    CancelOnDisconnect,
    Expired,
    EndOfDay,
    IocRemainder,
    FokNotFilled,
    MarketRemainder,
    AuctionRemainder,
    SelfTrade,
    // rejections
    UnknownInstrument,
    BadQuantity,
    BadPrice,
    BadTick,
    BadExpiry,
    PhaseClosed,
    NotInAuction,
    MaxQuantity,
    MaxValue,
    PriceCollar,
    CreditLimit,
    DuplicateOrderId,
    UnknownOrder,
    Count
};

const char* side_name(Side s);
const char* ord_type_name(OrdType t);
const char* tif_name(Tif t);
const char* state_name(OrderState s);
const char* reason_name(Reason r);

inline Side opposite(Side s) { return s == Side::Buy ? Side::Sell : Side::Buy; }
