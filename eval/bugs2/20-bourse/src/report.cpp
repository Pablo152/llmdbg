#include "report.h"

#include <algorithm>
#include <cmath>
#include <vector>

namespace {

void rule(FILE* out)
{
    std::fputs("------------------------------------------------------------------------------------------------\n", out);
}

std::string fmt_index(double v)
{
    char buf[32];
    std::snprintf(buf, sizeof buf, "%.2f", v);
    return buf;
}

void print_instruments(FILE* out, const ReportInputs& in)
{
    std::fprintf(out, "\nInstruments\n");
    rule(out);
    std::fprintf(out, "%-6s %9s %9s %9s %9s %9s %8s %11s %17s %6s %9s %4s\n", "symbol", "ref", "open", "high", "low",
                 "close", "change", "volume", "turnover", "trades", "vwap", "vola");
    for (const Instrument& i : in.ref->instruments()) {
        const InstrumentStats& s = in.stats->instrument(i.id);
        Price close = s.close != kNoPrice ? s.close : s.last;
        std::fprintf(out, "%-6s %9s %9s %9s %9s %9s %8s %11s %17s %6u %9s %4zu\n", i.symbol.c_str(),
                     format_price(i.ref_price).c_str(), format_price(s.open).c_str(), format_price(s.high).c_str(),
                     format_price(s.low).c_str(), format_price(close).c_str(),
                     format_change(i.ref_price, close).c_str(), format_qty(s.volume).c_str(),
                     format_amount(s.turnover).c_str(), s.trades, format_price(s.vwap()).c_str(),
                     in.engine->interruptions(i.id));
    }
    rule(out);
    std::fprintf(out, "%-6s %9s %9s %9s %9s %9s %8s %11s %17s %6llu\n", "total", "", "", "", "", "", "",
                 format_qty(in.stats->volume()).c_str(), format_amount(in.stats->turnover()).c_str(),
                 (unsigned long long)in.stats->trades());
}

void print_spreads(FILE* out, const ReportInputs& in)
{
    std::fprintf(out, "\nContinuous trading quality\n");
    rule(out);
    std::fprintf(out, "%-6s %10s %8s %13s %13s\n", "symbol", "quotes", "spread", "carried bid", "carried ask");
    for (const Instrument& i : in.ref->instruments()) {
        const InstrumentStats& s = in.stats->instrument(i.id);
        double bp = in.stats->avg_spread_bp(i.id);
        char spread[32];
        if (bp < 0)
            std::snprintf(spread, sizeof spread, "-");
        else
            std::snprintf(spread, sizeof spread, "%.1fbp", bp);
        std::fprintf(out, "%-6s %10u %8s %13s %13s\n", i.symbol.c_str(), s.quotes, spread,
                     format_qty(in.engine->carried_qty(i.id, Side::Buy)).c_str(),
                     format_qty(in.engine->carried_qty(i.id, Side::Sell)).c_str());
    }
}

void print_auctions(FILE* out, const ReportInputs& in)
{
    std::fprintf(out, "\nAuctions\n");
    rule(out);
    std::fprintf(out, "%-6s %-10s %-12s %-12s %9s %11s %11s %9s\n", "symbol", "kind", "call", "uncross", "price",
                 "volume", "surplus", "trigger");
    std::vector<const AuctionRecord*> recs;
    for (const AuctionRecord& a : in.stats->auctions())
        recs.push_back(&a);
    std::stable_sort(recs.begin(), recs.end(), [](const AuctionRecord* a, const AuctionRecord* b) {
        if (a->instr != b->instr)
            return a->instr < b->instr;
        return a->uncross < b->uncross;
    });
    for (const AuctionRecord* a : recs) {
        std::fprintf(out, "%-6s %-10s %-12s %-12s %9s %11s %11s %9s\n", in.ref->instrument(a->instr).symbol.c_str(),
                     auction_kind_name(a->kind), format_time(a->call_start).c_str(),
                     format_time(a->uncross).c_str(), format_price(a->px).c_str(), format_qty(a->volume).c_str(),
                     format_qty(a->surplus).c_str(), format_price(a->trigger_px).c_str());
    }
}

void print_index(FILE* out, const ReportInputs& in)
{
    const IndexCalculator& x = *in.index;
    std::fprintf(out, "\nIndex (equal-weighted, group A, %zu constituents, %zu fixings)\n", x.members(), x.fixings());
    rule(out);
    std::fprintf(out, "open %s  high %s  low %s  close %s\n", fmt_index(x.open()).c_str(), fmt_index(x.high()).c_str(),
                 fmt_index(x.low()).c_str(), fmt_index(x.close()).c_str());
}

void print_members(FILE* out, const ReportInputs& in)
{
    std::fprintf(out, "\nMembers\n");
    rule(out);
    std::fprintf(out, "%-7s %8s %6s %7s %7s %5s %7s %7s %11s %18s %11s %18s\n", "member", "accepted", "rejct", "fills",
                 "cancel", "cod", "ended", "carried", "bought", "buy value", "sold", "sell value");
    for (const Member& m : in.ref->members()) {
        const MemberActivity& a = in.engine->activity(m.id);
        Qty bought = 0, sold = 0;
        Amount bv = 0, sv = 0;
        for (const Position& p : in.engine->risk().member(m.id).positions) {
            bought += p.bought;
            sold += p.sold;
            bv += p.buy_value;
            sv += p.sell_value;
        }
        std::fprintf(out, "%-7s %8llu %6llu %7llu %7llu %5llu %7llu %7llu %11s %18s %11s %18s\n", m.code.c_str(),
                     (unsigned long long)a.accepted, (unsigned long long)a.rejected, (unsigned long long)a.fills,
                     (unsigned long long)a.cancelled, (unsigned long long)a.cod_cancelled,
                     (unsigned long long)a.exchange_ended, (unsigned long long)a.carried, format_qty(bought).c_str(),
                     format_amount(bv).c_str(), format_qty(sold).c_str(), format_amount(sv).c_str());
    }
}

void print_sessions(FILE* out, const ReportInputs& in)
{
    std::fprintf(out, "\nSessions\n");
    rule(out);
    std::fprintf(out, "%-10s %-12s %-12s %-18s %7s %7s %5s %6s %6s %4s\n", "session", "logon", "logoff", "reason",
                 "inbound", "orders", "gaps", "thrott", "fills", "cod");
    std::vector<const SessionRecord*> recs;
    for (const SessionRecord& r : in.gateway->history())
        recs.push_back(&r);
    std::stable_sort(recs.begin(), recs.end(), [&](const SessionRecord* a, const SessionRecord* b) {
        const std::string& na = in.ref->session(a->id).name;
        const std::string& nb = in.ref->session(b->id).name;
        if (na != nb)
            return na < nb;
        return a->logon < b->logon;
    });
    for (const SessionRecord* r : recs) {
        std::fprintf(out, "%-10s %-12s %-12s %-18s %7llu %7llu %5llu %6llu %6llu %4zu\n",
                     in.ref->session(r->id).name.c_str(), format_time(r->logon).c_str(),
                     format_time(r->logoff).c_str(), close_reason_name(r->reason),
                     (unsigned long long)r->counters.inbound, (unsigned long long)r->counters.application,
                     (unsigned long long)r->counters.sequence_gaps, (unsigned long long)r->counters.throttled,
                     (unsigned long long)r->counters.fills, r->cod_cancelled);
    }
    const GatewayCounters& g = in.gateway->counters();
    std::fprintf(out, "gateway: %llu messages, %llu logons (%llu duplicate), %llu while not logged on, %llu throttled, "
                      "%llu reports undeliverable\n",
                 (unsigned long long)g.messages, (unsigned long long)g.logons, (unsigned long long)g.duplicate_logons,
                 (unsigned long long)g.not_logged_on, (unsigned long long)g.throttled,
                 (unsigned long long)g.undeliverable);
}

void print_surveillance(FILE* out, const ReportInputs& in)
{
    const Surveillance& s = *in.surveillance;
    std::fprintf(out, "\nSurveillance (fill-and-cancel within 1s)\n");
    rule(out);
    std::vector<size_t> per_member(in.ref->members().size());
    for (const SurveillanceAlert& a : s.alerts())
        per_member[a.member]++;
    std::string list;
    for (const Member& m : in.ref->members()) {
        if (per_member[m.id] == 0)
            continue;
        if (!list.empty())
            list += ", ";
        list += m.code + " " + std::to_string(per_member[m.id]);
    }
    std::fprintf(out, "%llu orders watched, %zu alerts%s%s\n", (unsigned long long)s.watched(), s.alerts().size(),
                 list.empty() ? "" : ": ", list.c_str());
    std::fprintf(out, "%llu watches ended without a cancel (%s shares filled, %s still open)\n",
                 (unsigned long long)s.lapsed(), format_qty(s.lapsed_qty()).c_str(), format_qty(s.resting_qty()).c_str());
    for (const SurveillanceAlert& a : s.alerts())
        std::fprintf(out, "alert %s %s %s order %llu: filled %s, cancelled %s, %lld.%03lld s after entry\n",
                     format_time(a.ts).c_str(), in.ref->member(a.member).code.c_str(),
                     in.ref->instrument(a.instr).symbol.c_str(), (unsigned long long)a.order_id,
                     format_qty(a.filled).c_str(), format_qty(a.cancelled).c_str(), (long long)(a.on_book / kSecond),
                     (long long)(a.on_book % kSecond / kMilli));
}

void print_engine(FILE* out, const ReportInputs& in)
{
    const EngineCounters& n = in.engine->counters();
    std::fprintf(out, "\nEngine\n");
    rule(out);
    std::fprintf(out, "orders %llu, accepted %llu, rejected %llu, amended %llu (%llu refused), cancels %llu, "
                      "mass cancels %llu\n",
                 (unsigned long long)n.new_orders, (unsigned long long)n.accepted, (unsigned long long)n.rejected,
                 (unsigned long long)n.amends, (unsigned long long)n.amend_rejects, (unsigned long long)n.cancels,
                 (unsigned long long)n.mass_cancels);
    std::fprintf(out, "trades %llu, fills %llu, expired %llu, stops triggered %llu, iceberg refreshes %llu, "
                      "carried GTC %llu\n",
                 (unsigned long long)n.trades, (unsigned long long)n.fills, (unsigned long long)n.expired,
                 (unsigned long long)n.stops_triggered, (unsigned long long)n.iceberg_refreshes,
                 (unsigned long long)n.carried);
    std::string reasons;
    for (size_t r = 1; r < size_t(Reason::Count); r++) {
        if (n.by_reason[r] == 0)
            continue;
        if (!reasons.empty())
            reasons += ", ";
        reasons += reason_name(Reason(r));
        reasons += " " + std::to_string(n.by_reason[r]);
    }
    std::fprintf(out, "ended or refused by reason: %s\n", reasons.c_str());
    std::fprintf(out, "peak orders in memory %zu, open at close %zu (%zu stop orders waiting)\n",
                 in.engine->peak_orders(), in.engine->live_orders(), in.engine->waiting_stops());
    const ClearingFeed& c = *in.clearing;
    const RiskControl& rk = in.engine->risk();
    std::fprintf(out, "risk: %llu large orders reviewed, %llu still open after %llds (%s)\n",
                 (unsigned long long)rk.reviewed(), (unsigned long long)rk.still_open_at_review(),
                 (long long)(RiskControl::kReview / kSecond), format_amount(rk.open_value_at_review()).c_str());
    const DepthFeed& d = *in.depth;
    std::fprintf(out, "depth feed: %llu updates (%llu conflated), %llu deletes, digest %08x\n",
                 (unsigned long long)d.updates(), (unsigned long long)d.conflated(), (unsigned long long)d.deletes(),
                 d.digest());
    std::fprintf(out, "clearing: %llu fills allocated, feed digest %08x\n", (unsigned long long)c.fills(), c.digest());
    std::fprintf(out, "timers: %llu scheduled, %llu fired, %llu cancelled\n",
                 (unsigned long long)in.timers->scheduled(), (unsigned long long)in.timers->fired(),
                 (unsigned long long)in.timers->cancelled());
}

int self_check(FILE* out, const ReportInputs& in)
{
    int failed = 0;
    const ClearingFeed& c = *in.clearing;
    if (c.fills() != 2 * in.engine->counters().trades) {
        failed++;
        std::fprintf(out, "self-check: clearing saw %llu fills for %llu trades\n", (unsigned long long)c.fills(),
                     (unsigned long long)in.engine->counters().trades);
    }
    if (in.surveillance->open_watches() != 0) {
        failed++;
        std::fprintf(out, "self-check: %zu surveillance watches still open\n", in.surveillance->open_watches());
    }
    if (c.open_windows() != 0) {
        failed++;
        std::fprintf(out, "self-check: %zu allocations not sent\n", c.open_windows());
    }
    if (in.stats->trades() != in.engine->counters().trades) {
        failed++;
        std::fprintf(out, "self-check: market data shows %llu trades, engine %llu\n",
                     (unsigned long long)in.stats->trades(), (unsigned long long)in.engine->counters().trades);
    }
    return failed;
}

} // namespace

int print_report(FILE* out, const ReportInputs& in)
{
    const LogStats& l = *in.log;
    std::fprintf(out, "bourse end-of-day bulletin\n");
    std::fprintf(out, "capture %s: %zu records, %zu bytes, %zu malformed, crc %08x\n", in.log_path->c_str(),
                 l.records, l.bytes, l.malformed, l.crc);
    std::fprintf(out, "%zu instruments, %zu members, %zu sessions configured, peak %zu connected\n",
                 in.ref->instruments().size(), in.ref->members().size(), in.ref->sessions().size(),
                 in.gateway->peak_connected());
    print_instruments(out, in);
    print_spreads(out, in);
    print_auctions(out, in);
    print_index(out, in);
    print_members(out, in);
    print_sessions(out, in);
    print_surveillance(out, in);
    print_engine(out, in);
    std::fprintf(out, "\n");
    int failed = self_check(out, in);
    if (failed == 0)
        std::fprintf(out, "self-check: ok (%llu trades, %llu fills cleared)\n",
                     (unsigned long long)in.engine->counters().trades, (unsigned long long)in.clearing->fills());
    else
        std::fprintf(out, "self-check: FAILED (%d)\n", failed);
    return failed;
}
