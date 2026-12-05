#include "events.h"

const char* phase_name(Phase p)
{
    switch (p) {
    case Phase::Closed: return "closed";
    case Phase::PreOpen: return "pre-open";
    case Phase::Continuous: return "continuous";
    case Phase::VolatilityAuction: return "volatility auction";
    case Phase::ClosingAuction: return "closing auction";
    case Phase::PostClose: return "post-close";
    }
    return "?";
}

const char* auction_kind_name(AuctionKind k)
{
    switch (k) {
    case AuctionKind::Opening: return "opening";
    case AuctionKind::Volatility: return "volatility";
    case AuctionKind::Closing: return "closing";
    }
    return "?";
}

const char* exec_type_name(ExecType t)
{
    switch (t) {
    case ExecType::Accepted: return "accepted";
    case ExecType::Rejected: return "rejected";
    case ExecType::Fill: return "fill";
    case ExecType::Cancelled: return "cancelled";
    case ExecType::Expired: return "expired";
    case ExecType::Amended: return "amended";
    case ExecType::AmendRejected: return "amend rejected";
    case ExecType::CancelRejected: return "cancel rejected";
    case ExecType::Triggered: return "triggered";
    }
    return "?";
}

MdBus::MdBus(size_t instruments) : n_(instruments), ch_(new Channel[instruments]) {}

Subscription MdBus::on_trade(InstrId id, std::function<void(const TradeEvent&)> fn)
{
    return ch_[size_t(id)].trades.connect(std::move(fn));
}

Subscription MdBus::on_any_trade(std::function<void(const TradeEvent&)> fn)
{
    return any_trade_.connect(std::move(fn));
}

Subscription MdBus::on_quote(InstrId id, std::function<void(const QuoteEvent&)> fn)
{
    return ch_[size_t(id)].quotes.connect(std::move(fn));
}

Subscription MdBus::on_phase(std::function<void(const PhaseEvent&)> fn)
{
    return phase_.connect(std::move(fn));
}

Subscription MdBus::on_auction(std::function<void(const AuctionEvent&)> fn)
{
    return auction_.connect(std::move(fn));
}

void MdBus::publish(const TradeEvent& e)
{
    ch_[size_t(e.instr)].trades.emit(e);
    any_trade_.emit(e);
}

void MdBus::publish(const QuoteEvent& e)
{
    ch_[size_t(e.instr)].quotes.emit(e);
    quotes_published_++;
}

void MdBus::publish(const PhaseEvent& e)
{
    phase_.emit(e);
}

void MdBus::publish(const AuctionEvent& e)
{
    auction_.emit(e);
}
