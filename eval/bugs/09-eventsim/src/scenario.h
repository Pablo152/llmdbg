#pragma once

#include <cstdint>
#include <string>
#include <vector>

namespace chat {

class SessionManager;
class Transcript;

// One line of a scenario file:  @<time> <verb> <args...>
struct Step {
    unsigned line = 0;
    uint64_t time = 0;
    std::string verb;
    std::vector<std::string> args;   // leading words
    std::string rest;                // free text after the fixed arguments
};

class Scenario {
public:
    // Throws std::runtime_error with "file:line: message" on bad input.
    static Scenario load(const std::string& path);

    const std::vector<Step>& steps() const { return steps_; }
    const std::string& path() const { return path_; }

private:
    std::string path_;
    std::vector<Step> steps_;
};

struct RunStats {
    std::size_t steps = 0;
    std::size_t rejected = 0;
};

using StatsHook = void (*)(void* ctx, uint64_t now);

// Feeds the steps to the manager in order.  "stats" steps call the hook.
RunStats runScenario(const Scenario& sc, SessionManager& mgr, Transcript& log,
                     StatsHook stats, void* ctx);

}  // namespace chat
