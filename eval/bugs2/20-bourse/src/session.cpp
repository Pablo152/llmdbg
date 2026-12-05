#include "session.h"

#include "gateway.h"

const char* close_reason_name(CloseReason r)
{
    switch (r) {
    case CloseReason::Logout: return "logout";
    case CloseReason::ConnectionLost: return "connection lost";
    case CloseReason::HeartbeatTimeout: return "heartbeat timeout";
    case CloseReason::EndOfDay: return "end of day";
    }
    return "?";
}

Session::Session(const SessionConfig& cfg, Gateway& gw, TimerQueue& timers, Ts now)
    : cfg_(&cfg), gw_(&gw), timers_(&timers), logon_(now), last_rx_(now)
{
    recent_.reserve(size_t(cfg.max_msgs_per_sec));
    touch(now);
}

void Session::touch(Ts now)
{
    last_rx_ = now;
    // The client sends a heartbeat when it has nothing else to send; three
    // missed intervals end the session.
    heartbeat_ = timers_->at(now + 3 * cfg_->heartbeat_interval, [this] { gw_->heartbeat_timeout(id()); });
}

bool Session::over_rate(Ts now)
{
    const size_t limit = size_t(cfg_->max_msgs_per_sec);
    if (recent_.size() < limit) {
        recent_.push_back(now);
        return false;
    }
    // recent_[recent_pos_] is the oldest of the last `limit` messages.
    if (now - recent_[recent_pos_] < kSecond)
        return true;
    recent_[recent_pos_] = now;
    recent_pos_ = (recent_pos_ + 1) % limit;
    return false;
}

Admission Session::admit(const Msg& m)
{
    n_.inbound++;
    touch(m.ts);
    if (m.seq < next_seq_) {
        n_.duplicates++;
        return Admission::Duplicate;
    }
    Admission a = Admission::Ok;
    if (m.seq > next_seq_) {
        n_.sequence_gaps++;
        a = Admission::SequenceGap;
    }
    next_seq_ = m.seq + 1;
    switch (m.type) {
    case MsgType::New:
    case MsgType::Amend:
    case MsgType::Cancel:
    case MsgType::MassCancel:
        if (over_rate(m.ts)) {
            n_.throttled++;
            return Admission::Throttled;
        }
        n_.application++;
        break;
    case MsgType::Heartbeat:
        n_.heartbeats++;
        break;
    default:
        break;
    }
    return a;
}

void Session::on_exec(const ExecReport& r)
{
    n_.exec_reports++;
    if (r.type == ExecType::Fill)
        n_.fills++;
    else if (r.type == ExecType::Rejected || r.type == ExecType::AmendRejected || r.type == ExecType::CancelRejected)
        n_.rejects++;
}
