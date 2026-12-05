#include "invoice.h"
#include "util.h"

#include <algorithm>
#include <map>

namespace {

std::string options_text(const Customer &c)
{
    if (c.options.empty())
        return "none";
    std::string s;
    for (const std::string &o : c.options) {
        if (!s.empty())
            s += ", ";
        s += o;
    }
    return s;
}

} // namespace

std::vector<Invoice> build_invoices(const InvoiceContext &ctx)
{
    std::map<std::pair<std::string, std::string>, Money> caps;
    for (const trl::Cap &c : ctx.prog.caps)
        caps[{c.plan, c.bucket}] = c.amount;

    std::vector<Invoice> out(ctx.book.size());
    std::vector<std::map<std::string, BucketLine>> lines(ctx.book.size());
    for (size_t i = 0; i < out.size(); i++)
        out[i].customer = static_cast<int>(i);

    for (size_t r = 0; r < ctx.run.rated.size(); r++) {
        const RatedCall &rc = ctx.run.rated[r];
        const CallRecord &call = ctx.calls[rc.call];
        Invoice &inv = out[rc.customer];
        BucketLine &b = lines[rc.customer][ctx.pool.str(rc.bucket)];
        b.calls++;
        b.seconds += call.duration;
        b.charged += rc.charge;
        inv.items.push_back(r);
    }

    for (size_t i = 0; i < out.size(); i++) {
        Invoice &inv = out[i];
        const Customer &cust = ctx.book.at(i);
        for (auto &kv : lines[i]) {
            BucketLine b = kv.second;
            b.name = kv.first;
            auto cap = caps.find({cust.plan, b.name});
            if (cap != caps.end()) {
                b.cap = cap->second;
                b.billed = std::min(b.charged, b.cap);
            } else {
                b.billed = b.charged;
            }
            inv.calls += b.calls;
            inv.seconds += b.seconds;
            inv.charged += b.charged;
            inv.billed += b.billed;
            inv.buckets.push_back(b);
        }
        std::stable_sort(inv.items.begin(), inv.items.end(), [&ctx](size_t a, size_t b) {
            const CallRecord &ca = ctx.calls[ctx.run.rated[a].call];
            const CallRecord &cb = ctx.calls[ctx.run.rated[b].call];
            if (ca.start != cb.start)
                return ca.start < cb.start;
            return ca.seq < cb.seq;
        });
    }
    return out;
}

void print_header(FILE *out, const InvoiceContext &ctx, const std::string &period,
                  size_t calls_read)
{
    std::fprintf(out, "%s -- rating run for %s\n", ctx.prog.tariff.c_str(), period.c_str());
    std::fprintf(out, "calls read %zu, rated %zu, outside the period %zu, rejected %zu\n",
                 calls_read, ctx.run.rated.size(), ctx.run.outside, ctx.run.rejected);
}

void print_summary(FILE *out, const InvoiceContext &ctx, const std::vector<Invoice> &invoices)
{
    std::fprintf(out, "\n%-9s %-26s %-10s %6s %11s %10s %10s\n", "customer", "name", "plan",
                 "calls", "duration", "charged", "billed");
    int calls = 0;
    int64_t secs = 0;
    Money charged = 0, billed = 0;
    for (const Invoice &inv : invoices) {
        const Customer &c = ctx.book.at(inv.customer);
        std::fprintf(out, "%-9s %-26s %-10s %6d %11s %10s %10s\n", c.id.c_str(),
                     c.name.substr(0, 26).c_str(), c.plan.c_str(), inv.calls,
                     format_duration(inv.seconds).c_str(), format_money(inv.charged).c_str(),
                     format_money(inv.billed).c_str());
        calls += inv.calls;
        secs += inv.seconds;
        charged += inv.charged;
        billed += inv.billed;
    }
    std::fprintf(out, "%-9s %-26s %-10s %6d %11s %10s %10s\n", "total", "", "", calls,
                 format_duration(secs).c_str(), format_money(charged).c_str(),
                 format_money(billed).c_str());
}

void print_itemised(FILE *out, const InvoiceContext &ctx, const Invoice &inv)
{
    const Customer &c = ctx.book.at(inv.customer);
    std::fprintf(out, "\nItemised calls -- %s %s (%s), plan %s, options %s\n\n", c.id.c_str(),
                 c.name.c_str(), ctx.plan.format(c.number).c_str(), c.plan.c_str(),
                 options_text(c).c_str());
    std::fprintf(out, "%-10s  %-8s  %-20s %-10s %-7s %9s  %-9s %8s\n", "date", "time", "number",
                 "zone", "abroad", "duration", "bucket", "charge");
    for (size_t idx : inv.items) {
        const RatedCall &rc = ctx.run.rated[idx];
        const CallRecord &call = ctx.calls[rc.call];
        const PrefixEntry *e = ctx.plan.lookup(call.number);
        std::fprintf(out, "%-10s  %-8s  %-20s %-10s %-7s %9s  %-9s %8s\n",
                     format_date(call.start).c_str(), format_clock(call.start).c_str(),
                     ctx.plan.format(call.number).c_str(), zone_name(e ? e->zone : static_cast<uint8_t>(Z_UNKNOWN)),
                     call.visited.empty() ? "-" : call.visited.c_str(),
                     format_duration(call.duration).c_str(), ctx.pool.str(rc.bucket).c_str(),
                     format_money(rc.charge).c_str());
    }
    std::fprintf(out, "\n%-10s %6s %11s %10s %10s %10s\n", "bucket", "calls", "duration",
                 "charged", "cap", "billed");
    for (const BucketLine &b : inv.buckets)
        std::fprintf(out, "%-10s %6d %11s %10s %10s %10s\n", b.name.c_str(), b.calls,
                     format_duration(b.seconds).c_str(), format_money(b.charged).c_str(),
                     b.cap >= 0 ? format_money(b.cap).c_str() : "-",
                     format_money(b.billed).c_str());
    std::fprintf(out, "%-10s %6d %11s %10s %10s %10s\n", "total", inv.calls,
                 format_duration(inv.seconds).c_str(), format_money(inv.charged).c_str(), "",
                 format_money(inv.billed).c_str());
    bool header = false;
    for (const auto &u : ctx.run.usage) {
        if (u.first.first != inv.customer)
            continue;
        if (!header)
            std::fprintf(out, "\n%-10s %18s\n", "allowance", "used");
        header = true;
        std::fprintf(out, "%-10s %18s\n", u.first.second.c_str(),
                     format_duration(u.second).c_str());
    }
    std::fprintf(out, "\ntotal due %s EUR\n", format_money(inv.billed).c_str());
}
