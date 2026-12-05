#include "gateway.h"

Gateway::Gateway(const RefData& ref, TimerQueue& timers, Engine& engine, ExecBus& exec)
    : ref_(ref), timers_(timers), engine_(engine), not_logged_on_(ref.sessions().size())
{
    exec_sub_ = exec.connect([this](const ExecReport& r) { deliver(r); });
}

const Session* Gateway::find(SessionId id) const
{
    auto it = sessions_.find(id);
    return it == sessions_.end() ? nullptr : &it->second;
}

void Gateway::logon(const Msg& m)
{
    if (sessions_.count(m.session)) {
        n_.duplicate_logons++;
        sessions_.at(m.session).admit(m);
        return;
    }
    n_.logons++;
    auto it = sessions_.emplace(std::piecewise_construct, std::forward_as_tuple(m.session),
                                std::forward_as_tuple(ref_.session(m.session), *this, timers_, m.ts))
                  .first;
    it->second.admit(m);
    if (sessions_.size() > peak_)
        peak_ = sessions_.size();
}

void Gateway::on_message(const Msg& m)
{
    n_.messages++;
    if (m.type == MsgType::Logon) {
        logon(m);
        return;
    }
    auto it = sessions_.find(m.session);
    if (it == sessions_.end()) {
        n_.not_logged_on++;
        not_logged_on_[m.session]++;
        return;
    }
    Session& s = it->second;
    if (m.type == MsgType::Drop) {
        close(m.session, CloseReason::ConnectionLost);
        return;
    }
    Admission a = s.admit(m);
    if (a == Admission::Duplicate)
        return;
    if (a == Admission::Throttled) {
        n_.throttled++;
        return;
    }
    switch (m.type) {
    case MsgType::New:
        engine_.new_order(m);
        break;
    case MsgType::Amend:
        engine_.amend_order(m);
        break;
    case MsgType::Cancel:
        engine_.cancel_order(m);
        break;
    case MsgType::MassCancel:
        engine_.mass_cancel(m);
        break;
    case MsgType::Logout:
        close(m.session, CloseReason::Logout);
        break;
    default:
        break;
    }
}

void Gateway::heartbeat_timeout(SessionId id)
{
    if (sessions_.count(id))
        close(id, CloseReason::HeartbeatTimeout);
}

void Gateway::close(SessionId id, CloseReason why)
{
    auto it = sessions_.find(id);
    if (it == sessions_.end())
        return;
    Session& s = it->second;
    if ((why == CloseReason::ConnectionLost || why == CloseReason::HeartbeatTimeout) &&
        s.config().cancel_on_disconnect)
        s.count_cod(engine_.cancel_session_orders(id));
    history_.push_back(SessionRecord{id, s.logon_time(), timers_.now(), why, s.counters(), s.cod_cancelled()});
    sessions_.erase(it);
}

void Gateway::deliver(const ExecReport& r)
{
    auto it = sessions_.find(r.session);
    if (it == sessions_.end()) {
        n_.undeliverable++;
        return;
    }
    it->second.on_exec(r);
}

void Gateway::end_of_day()
{
    while (!sessions_.empty())
        close(sessions_.begin()->first, CloseReason::EndOfDay);
}
