// rater: rates a month of call detail records against a tariff written in
// the tariff rules language, and prints the invoice run.
//
//   rater [--month YYYY-MM] [--itemize CUSTOMER] RULES CUSTOMERS CDRFILE
#include "../lib/compiler.h"
#include "../lib/strpool.h"
#include "calls.h"
#include "clock.h"
#include "customers.h"
#include "host.h"
#include "invoice.h"
#include "numplan.h"
#include "rating.h"
#include "util.h"

#include <algorithm>
#include <cstdio>
#include <exception>
#include <memory>
#include <string>
#include <vector>

namespace {

void usage()
{
    std::fprintf(stderr,
                 "usage: rater [--month YYYY-MM] [--itemize CUSTOMER] RULES CUSTOMERS CDRFILE\n");
}

int fail(const std::string &msg)
{
    std::fprintf(stderr, "rater: %s\n", msg.c_str());
    return 1;
}

struct Args {
    std::string month;
    std::string itemize;
    std::string rules;
    std::string customers;
    std::string calls;
};

bool parse_args(int argc, char **argv, Args *a)
{
    std::vector<std::string> pos;
    for (int i = 1; i < argc; i++) {
        std::string s = argv[i];
        if ((s == "--month" || s == "--itemize") && i + 1 < argc) {
            (s == "--month" ? a->month : a->itemize) = argv[++i];
        } else if (starts_with(s, "--month=")) {
            a->month = s.substr(8);
        } else if (starts_with(s, "--itemize=")) {
            a->itemize = s.substr(10);
        } else if (s.size() > 1 && s[0] == '-') {
            return false;
        } else {
            pos.push_back(s);
        }
    }
    if (pos.size() != 3)
        return false;
    a->rules = pos[0];
    a->customers = pos[1];
    a->calls = pos[2];
    return true;
}

// The month to bill: the one given, or else the month of the earliest call.
bool billing_month(const Args &a, const std::vector<CallRecord> &calls, int *y, int *m)
{
    if (!a.month.empty())
        return parse_month(a.month, y, m);
    if (calls.empty())
        return false;
    Timestamp first = calls[0].start;
    for (const CallRecord &c : calls)
        first = std::min(first, c.start);
    std::string d = format_date(first);
    return parse_month(d.substr(0, 7), y, m);
}

} // namespace

int main(int argc, char **argv)
{
    Args args;
    if (!parse_args(argc, argv, &args)) {
        usage();
        return 2;
    }

    std::string source;
    if (!read_file(args.rules, &source))
        return fail(args.rules + ": cannot read file");

    trl::StrPool pool;
    trl::HostSpec spec = RatingHost::spec();
    std::unique_ptr<trl::Program> prog;
    try {
        prog = trl::compile_rules(source, spec, pool);
    } catch (const trl::CompileError &e) {
        return fail(trl::format_diag(args.rules, e.loc, e.what()));
    }
    int entry = prog->find_function("rate");
    if (entry < 0 || prog->funcs[entry].nparams != 0 || prog->funcs[entry].ret != trl::Type::Money)
        return fail(args.rules + ": the tariff must define fn rate() -> money");

    NumberPlan plan;
    CustomerBook book;
    std::string err;
    if (!book.load(args.customers, &err))
        return fail(err);
    std::vector<CallRecord> calls;
    if (!load_calls(args.calls, plan, book, &calls, &err))
        return fail(err);

    int year, month;
    if (!billing_month(args, calls, &year, &month))
        return fail(args.month.empty() ? "no calls to rate" : "bad month '" + args.month + "'");

    int itemize = -1;
    if (!args.itemize.empty()) {
        itemize = book.find(args.itemize);
        if (itemize < 0)
            return fail("unknown customer '" + args.itemize + "'");
    }

    RatingHost host(pool, plan, book);
    RatingRun run;
    try {
        run = rate_calls(*prog, host, book, calls, month_start(year, month),
                         month_end(year, month));
    } catch (const std::exception &e) {
        return fail(e.what());
    }
    for (const std::string &p : run.problems)
        std::fprintf(stderr, "rater: %s\n", p.c_str());

    InvoiceContext ctx{*prog, pool, book, calls, run, plan};
    std::vector<Invoice> invoices = build_invoices(ctx);
    print_header(stdout, ctx, format_month(year, month), calls.size());
    if (itemize >= 0)
        print_itemised(stdout, ctx, invoices[itemize]);
    else
        print_summary(stdout, ctx, invoices);
    return run.rejected == 0 ? 0 : 1;
}
