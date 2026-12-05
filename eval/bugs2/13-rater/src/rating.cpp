#include "rating.h"
#include "../lib/vm.h"

namespace {
constexpr size_t kMaxProblems = 20;
}

RatingRun rate_calls(const trl::Program &prog, RatingHost &host, const CustomerBook &book,
                     const std::vector<CallRecord> &calls, Timestamp from, Timestamp until)
{
    RatingRun run;
    int entry = prog.find_function("rate");
    trl::VM vm(prog);
    host.use_program(prog);

    auto problem = [&run](const CallRecord &c, const std::string &msg) {
        run.rejected++;
        if (run.problems.size() < kMaxProblems)
            run.problems.push_back("record " + std::to_string(c.seq) + " (block " +
                                   std::to_string(c.block) + "): " + msg);
    };

    for (size_t i = 0; i < calls.size(); i++) {
        const CallRecord &c = calls[i];
        if (c.start < from || c.start >= until) {
            run.outside++;
            continue;
        }
        int cust = book.find(c.customer);
        if (cust < 0) {
            problem(c, "no customer with number " + c.calling);
            continue;
        }
        host.begin_call(c, cust);
        Money raw;
        try {
            raw = vm.call(entry, nullptr, 0, host);
        } catch (const trl::RuntimeError &e) {
            problem(c, "rules error in " + e.function + " (line " + std::to_string(e.line) +
                           "): " + e.what());
            continue;
        }
        if (raw < 0) {
            problem(c, "negative charge");
            continue;
        }
        RatedCall rc;
        rc.call = i;
        rc.customer = cust;
        rc.charge = round_cents(raw);
        rc.bucket = host.bucket();
        run.rated.push_back(rc);
    }
    run.instructions = vm.instructions();
    run.usage = host.usage();
    return run;
}
