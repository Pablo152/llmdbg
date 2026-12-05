#include "scenario.h"

#include <cstdlib>
#include <fstream>
#include <map>
#include <sstream>
#include <stdexcept>

#include "manager.h"
#include "transcript.h"

namespace chat {

namespace {

// Number of leading word arguments each verb takes; the remainder of the
// line (if the verb wants one) becomes Step::rest.
struct VerbSpec {
    std::size_t words;
    bool text;
};

const std::map<std::string, VerbSpec>& verbs() {
    static const std::map<std::string, VerbSpec> v = {
        {"connect", {1, false}}, {"disconnect", {1, false}},
        {"join", {2, false}},    {"leave", {2, false}},
        {"say", {2, true}},      {"dm", {2, true}},
        {"read", {2, false}},    {"tick", {0, false}},
        {"stats", {0, false}},
    };
    return v;
}

[[noreturn]] void bad(const std::string& path, unsigned line, const std::string& msg) {
    throw std::runtime_error(path + ":" + std::to_string(line) + ": " + msg);
}

std::string trimLeft(const std::string& s) {
    std::size_t i = s.find_first_not_of(" \t");
    return i == std::string::npos ? std::string() : s.substr(i);
}

}  // namespace

Scenario Scenario::load(const std::string& path) {
    std::ifstream in(path);
    if (!in)
        throw std::runtime_error("cannot open " + path);
    Scenario sc;
    sc.path_ = path;
    std::string raw;
    unsigned lineno = 0;
    uint64_t last = 0;
    while (std::getline(in, raw)) {
        ++lineno;
        const std::string line = trimLeft(raw);
        if (line.empty() || line[0] == '#')
            continue;
        if (line[0] != '@')
            bad(path, lineno, "expected @<time>");
        std::istringstream is(line.substr(1));
        Step st;
        st.line = lineno;
        if (!(is >> st.time))
            bad(path, lineno, "bad time");
        if (st.time < last)
            bad(path, lineno, "time goes backwards");
        last = st.time;
        if (!(is >> st.verb))
            bad(path, lineno, "missing verb");
        auto spec = verbs().find(st.verb);
        if (spec == verbs().end())
            bad(path, lineno, "unknown verb '" + st.verb + "'");
        for (std::size_t i = 0; i < spec->second.words; ++i) {
            std::string w;
            if (!(is >> w))
                bad(path, lineno, st.verb + " needs " + std::to_string(spec->second.words) +
                                      " arguments");
            st.args.push_back(w);
        }
        std::string rest;
        std::getline(is, rest);
        st.rest = trimLeft(rest);
        if (spec->second.text && st.rest.empty())
            bad(path, lineno, st.verb + " needs a message");
        if (!spec->second.text && !st.rest.empty())
            bad(path, lineno, "trailing text after " + st.verb);
        sc.steps_.push_back(std::move(st));
    }
    return sc;
}

RunStats runScenario(const Scenario& sc, SessionManager& mgr, Transcript& log,
                     StatsHook stats, void* ctx) {
    RunStats rs;
    for (const Step& st : sc.steps()) {
        bool ok = true;
        const auto& a = st.args;
        if (st.verb == "connect")
            ok = mgr.connect(a[0], st.time);
        else if (st.verb == "disconnect")
            ok = mgr.disconnect(a[0], st.time);
        else if (st.verb == "join")
            ok = mgr.join(a[0], a[1], st.time);
        else if (st.verb == "leave")
            ok = mgr.leave(a[0], a[1], st.time);
        else if (st.verb == "say")
            ok = mgr.say(a[0], a[1], st.rest, st.time);
        else if (st.verb == "dm")
            ok = mgr.direct(a[0], a[1], st.rest, st.time);
        else if (st.verb == "read")
            ok = mgr.read(a[0], std::strtoul(a[1].c_str(), nullptr, 10), st.time);
        else if (st.verb == "tick")
            mgr.tick(st.time);
        else if (st.verb == "stats" && stats)
            stats(ctx, st.time);
        ++rs.steps;
        if (!ok) {
            ++rs.rejected;
            log.line(st.time, "rejected: " + sc.path() + ":" + std::to_string(st.line) + " " +
                                  st.verb);
        }
    }
    return rs;
}

}  // namespace chat
