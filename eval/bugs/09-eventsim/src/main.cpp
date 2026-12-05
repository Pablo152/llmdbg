// eventsim: replays a chat-server scenario (connections, rooms, messages,
// timer ticks) against the in-process event bus and prints the server-side
// transcript followed by traffic statistics.

#include <cstdlib>
#include <cstring>
#include <exception>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

#include "bots.h"
#include "bus.h"
#include "manager.h"
#include "scenario.h"
#include "transcript.h"

namespace {

struct World {
    chat::EventBus* bus;
    chat::SessionManager* mgr;
    chat::Transcript* log;
};

void printStats(void* ctx, uint64_t now) {
    auto* w = static_cast<World*>(ctx);
    std::ostringstream os;
    os << "stats: " << w->mgr->active() << " active, " << w->mgr->parked() << " parked, "
       << w->bus->topicCount() << " topics, " << w->bus->published() << " published, "
       << w->bus->delivered() << " delivered";
    w->log->line(now, os.str());
}

void usage() {
    std::cerr << "usage: eventsim [--idle SECONDS] [--grace SECONDS] scenario\n";
    std::exit(2);
}

}  // namespace

int main(int argc, char** argv) {
    chat::ServerConfig cfg;
    std::string path;
    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--idle") == 0 && i + 1 < argc)
            cfg.idleTimeout = std::strtoull(argv[++i], nullptr, 10);
        else if (std::strcmp(argv[i], "--grace") == 0 && i + 1 < argc)
            cfg.resumeGrace = std::strtoull(argv[++i], nullptr, 10);
        else if (argv[i][0] == '-' || !path.empty())
            usage();
        else
            path = argv[i];
    }
    if (path.empty() || cfg.idleTimeout == 0)
        usage();

    try {
        chat::Scenario sc = chat::Scenario::load(path);
        chat::Transcript log(std::cout);
        chat::EventBus bus;
        chat::SessionManager mgr(bus, log, cfg);

        chat::AuditLog audit(bus);
        chat::Moderator mod(bus, log, {"spam", "crypto giveaway"});
        chat::Concierge concierge(bus, log,
                                  [&mgr](const std::string& room) { return mgr.roster(room); });
        mgr.onNewRoom([&](const std::string& room) {
            audit.watch(room);
            mod.watch(room);
            concierge.watch(room);
        });

        World w{&bus, &mgr, &log};
        chat::RunStats rs = chat::runScenario(sc, mgr, log, printStats, &w);

        log.raw("---");
        log.raw("steps: " + std::to_string(rs.steps) + " (" + std::to_string(rs.rejected) +
                " rejected)");
        log.raw("sessions: " + std::to_string(mgr.active()) + " active, " +
                std::to_string(mgr.parked()) + " parked, " + std::to_string(mgr.reaped()) +
                " timed out, " + std::to_string(mgr.resumed()) + " resumed");
        log.raw("bus: " + std::to_string(bus.published()) + " published, " +
                std::to_string(bus.delivered()) + " delivered, max nesting " +
                std::to_string(bus.maxDepth()));
        log.raw("moderator: " + std::to_string(mod.removed()) + " removed");
        audit.report(log);
    } catch (const std::exception& e) {
        std::cerr << "eventsim: " << e.what() << "\n";
        return 1;
    }
    return 0;
}
