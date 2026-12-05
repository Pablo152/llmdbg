#include "types.h"

const char* side_name(Side s)
{
    return s == Side::Buy ? "buy" : "sell";
}

const char* ord_type_name(OrdType t)
{
    switch (t) {
    case OrdType::Limit: return "limit";
    case OrdType::Market: return "market";
    case OrdType::Stop: return "stop";
    case OrdType::StopLimit: return "stop-limit";
    }
    return "?";
}

const char* tif_name(Tif t)
{
    switch (t) {
    case Tif::Day: return "DAY";
    case Tif::Gtc: return "GTC";
    case Tif::Gtt: return "GTT";
    case Tif::Ioc: return "IOC";
    case Tif::Fok: return "FOK";
    }
    return "?";
}

const char* state_name(OrderState s)
{
    switch (s) {
    case OrderState::New: return "new";
    case OrderState::Resting: return "resting";
    case OrderState::Filled: return "filled";
    case OrderState::Cancelled: return "cancelled";
    case OrderState::Expired: return "expired";
    case OrderState::Rejected: return "rejected";
    }
    return "?";
}

const char* reason_name(Reason r)
{
    switch (r) {
    case Reason::None: return "-";
    case Reason::ClientCancel: return "client cancel";
    case Reason::MassCancel: return "mass cancel";
    case Reason::CancelOnDisconnect: return "cancel on disconnect";
    case Reason::Expired: return "expired";
    case Reason::EndOfDay: return "end of day";
    case Reason::IocRemainder: return "IOC remainder";
    case Reason::FokNotFilled: return "FOK not filled";
    case Reason::MarketRemainder: return "market order remainder";
    case Reason::AuctionRemainder: return "unexecuted in auction";
    case Reason::SelfTrade: return "self-trade prevention";
    case Reason::UnknownInstrument: return "unknown instrument";
    case Reason::BadQuantity: return "bad quantity";
    case Reason::BadPrice: return "bad price";
    case Reason::BadTick: return "price not on tick";
    case Reason::BadExpiry: return "bad expiry";
    case Reason::PhaseClosed: return "instrument closed";
    case Reason::NotInAuction: return "not allowed in auction";
    case Reason::MaxQuantity: return "max order quantity";
    case Reason::MaxValue: return "max order value";
    case Reason::PriceCollar: return "price collar";
    case Reason::CreditLimit: return "credit limit";
    case Reason::DuplicateOrderId: return "duplicate order id";
    case Reason::UnknownOrder: return "unknown order";
    case Reason::Count: break;
    }
    return "?";
}
