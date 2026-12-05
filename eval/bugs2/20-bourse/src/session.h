// One logged-on gateway session.
#pragma once

#include "events.h"
#include "msg.h"
#include "refdata.h"
#include "timer_queue.h"

#include <vector>

class Gateway;

enum class Admission : uint8_t { Ok, SequenceGap, Duplicate, Throttled };

enum class CloseReason : uint8_t { Logout, ConnectionLost, HeartbeatTimeout, EndOfDay };

const char* close_reason_name(CloseReason r);

struct SessionCounters {
    uint64_t inbound = 0;     // every message seen while logged on
    uint64_t application = 0; // order entry messages passed to the engine
    uint64_t heartbeats = 0;
    uint64_t sequence_gaps = 0;
    uint64_t duplicates = 0;
    uint64_t throttled = 0;
    uint64_t exec_reports = 0;
    uint64_t fills = 0;
    uint64_t rejects = 0;
};

class Session {
public:
    Session(const SessionConfig& cfg, Gateway& gw, TimerQueue& timers, Ts now);

    SessionId id() const { return cfg_->id; }
    const SessionConfig& config() const { return *cfg_; }
    Ts logon_time() const { return logon_; }
    Ts last_activity() const { return last_rx_; }
    const SessionCounters& counters() const { return n_; }

    // Checks an inbound message's sequence number and, for order entry,
    // the message rate. Every inbound message counts as activity.
    Admission admit(const Msg& m);
    void on_exec(const ExecReport& r);
    void count_cod(size_t n) { cod_cancelled_ += n; }
    size_t cod_cancelled() const { return cod_cancelled_; }

private:
    void touch(Ts now);
    bool over_rate(Ts now);

    const SessionConfig* cfg_;
    Gateway* gw_;
    TimerQueue* timers_;
    Ts logon_;
    Ts last_rx_;
    uint64_t next_seq_ = 1;
    std::vector<Ts> recent_; // times of the last max_msgs_per_sec order-entry messages
    size_t recent_pos_ = 0;
    SessionCounters n_;
    size_t cod_cancelled_ = 0;
    TimerHandle heartbeat_;
};
