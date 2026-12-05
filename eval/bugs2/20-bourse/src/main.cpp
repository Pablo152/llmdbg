// bourse: replays a day's gateway capture through the exchange simulator
// and prints the end-of-day bulletin.
#include "clearing.h"
#include "depth_feed.h"
#include "engine.h"
#include "gateway.h"
#include "msg.h"
#include "refdata.h"
#include "report.h"
#include "stats.h"
#include "surveillance.h"

#include <algorithm>
#include <cstdio>
#include <cstring>
#include <string>

static void usage()
{
    std::fprintf(stderr, "usage: bourse [-r REFDIR] [-a FEED] CAPTURE\n"
                         "  CAPTURE gateway capture of one trading day\n"
                         "  REFDIR  directory with instruments.csv, members.csv and sessions.csv\n"
                         "          (default: the directory of CAPTURE)\n"
                         "  FEED    also write the day's clearing allocations to this file\n");
}

int main(int argc, char** argv)
{
    std::string refdir, log_path, feed_path;
    for (int i = 1; i < argc; i++) {
        if (std::strcmp(argv[i], "-r") == 0 && i + 1 < argc) {
            refdir = argv[++i];
        } else if (std::strcmp(argv[i], "-a") == 0 && i + 1 < argc) {
            feed_path = argv[++i];
        } else if (argv[i][0] == '-') {
            usage();
            return 2;
        } else if (log_path.empty()) {
            log_path = argv[i];
        } else {
            usage();
            return 2;
        }
    }
    if (log_path.empty()) {
        usage();
        return 2;
    }
    if (refdir.empty()) {
        size_t slash = log_path.rfind('/');
        refdir = slash == std::string::npos ? "." : log_path.substr(0, slash);
    }

    RefData ref;
    std::string err;
    if (!ref.load(refdir, &err)) {
        std::fprintf(stderr, "bourse: %s\n", err.c_str());
        return 2;
    }
    OrderLog log(ref);
    if (!log.load(log_path, &err)) {
        std::fprintf(stderr, "bourse: %s\n", err.c_str());
        return 2;
    }

    SimClock clock;
    TimerQueue timers(clock);
    MdBus md(ref.instruments().size());
    ExecBus exec;
    Engine engine(ref, timers, md, exec);
    MarketStats stats(ref, md);
    Surveillance surveillance(ref, md, exec, timers);
    ScheduleConfig sched;
    IndexCalculator index(ref, md, timers, sched.open_a, sched.closing_uncross);
    DepthFeed depth(md, exec, timers);
    ClearingFeed clearing(ref, md, exec, timers);
    Gateway gateway(ref, timers, engine, exec);

    engine.start();
    for (const Msg& m : log.messages()) {
        timers.run_until(m.ts);
        gateway.on_message(m);
    }
    timers.run_until(sched.end_of_day);
    gateway.end_of_day();
    clearing.end_of_day();

    if (!feed_path.empty()) {
        FILE* f = std::fopen(feed_path.c_str(), "w");
        if (f == nullptr) {
            std::fprintf(stderr, "bourse: %s: cannot write\n", feed_path.c_str());
            return 2;
        }
        std::string text = clearing.feed_text();
        std::fprintf(f, "# clearing allocations %s\n# time,order,clid,member,session,symbol,side,capacity,qty,avg_price,fills\n",
                     log_path.c_str());
        std::fputs(text.c_str(), f);
        std::fprintf(f, "#END allocations=%zu digest=%08x\n", size_t(std::count(text.begin(), text.end(), '\n')),
                     clearing.digest());
        std::fclose(f);
    }

    ReportInputs in{&ref, &log_path, &log.stats(), &timers, &engine, &stats, &index, &gateway, &clearing, &surveillance, &depth};
    int failed = print_report(stdout, in);
    return failed == 0 ? 0 : 1;
}
