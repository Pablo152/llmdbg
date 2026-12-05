// Order-entry gateway: session logon/logout, heartbeats, sequence and rate
// checks, cancel on disconnect, and routing of execution reports.
#pragma once

#include "engine.h"
#include "msg.h"
#include "session.h"

#include <map>
#include <vector>

struct SessionRecord {
    SessionId id;
    Ts logon;
    Ts logoff;
    CloseReason reason;
    SessionCounters counters;
    size_t cod_cancelled;
};

struct GatewayCounters {
    uint64_t messages = 0;
    uint64_t logons = 0;
    uint64_t duplicate_logons = 0;
    uint64_t not_logged_on = 0;  // messages for a session that is not logged on
    uint64_t throttled = 0;
    uint64_t undeliverable = 0;  // execution reports for sessions that are gone
};

class Gateway {
public:
    Gateway(const RefData& ref, TimerQueue& timers, Engine& engine, ExecBus& exec);
    Gateway(const Gateway&) = delete;
    Gateway& operator=(const Gateway&) = delete;

    void on_message(const Msg& m);
    void heartbeat_timeout(SessionId id);
    // Logs every remaining session out.
    void end_of_day();

    const Session* find(SessionId id) const;
    const std::vector<SessionRecord>& history() const { return history_; }
    const GatewayCounters& counters() const { return n_; }
    uint64_t not_logged_on(SessionId id) const { return not_logged_on_[id]; }
    size_t connected() const { return sessions_.size(); }
    size_t peak_connected() const { return peak_; }

private:
    void logon(const Msg& m);
    void close(SessionId id, CloseReason why);
    void deliver(const ExecReport& r);

    const RefData& ref_;
    TimerQueue& timers_;
    Engine& engine_;
    std::map<SessionId, Session> sessions_;
    std::vector<SessionRecord> history_;
    std::vector<uint64_t> not_logged_on_;
    GatewayCounters n_;
    size_t peak_ = 0;
    Subscription exec_sub_;
};
