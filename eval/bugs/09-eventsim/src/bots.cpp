#include "bots.h"

#include <algorithm>
#include <cctype>
#include <sstream>

namespace chat {

// ---- AuditLog -------------------------------------------------------------

AuditLog::~AuditLog() {
    for (const auto& r : rooms_)
        bus_.unsubscribe(roomTopic(r.first), this);
}

void AuditLog::watch(const std::string& room) {
    if (rooms_.count(room))
        return;
    rooms_[room];
    bus_.subscribe(roomTopic(room), this);
}

void AuditLog::onEvent(const Event& e) {
    auto it = rooms_.find(e.topic.substr(5));
    if (it == rooms_.end())
        return;
    Counts& c = it->second;
    switch (e.kind) {
    case EventKind::Message:
        ++c.messages;
        c.speakers.insert(e.from);
        break;
    case EventKind::Joined: ++c.joins; break;
    case EventKind::Left: ++c.leaves; break;
    case EventKind::Notice: ++c.notices; break;
    case EventKind::Direct: break;
    }
}

void AuditLog::report(Transcript& log) const {
    for (const auto& r : rooms_) {
        const Counts& c = r.second;
        std::ostringstream os;
        os << "audit " << r.first << ": " << c.messages << " messages from "
           << c.speakers.size() << " speakers, " << c.joins << " joins, "
           << c.leaves << " leaves, " << c.notices << " notices";
        log.raw(os.str());
    }
}

// ---- Moderator ------------------------------------------------------------

Moderator::~Moderator() {
    for (const auto& r : rooms_)
        bus_.unsubscribe(roomTopic(r), this);
}

void Moderator::watch(const std::string& room) {
    if (rooms_.insert(room).second)
        bus_.subscribe(roomTopic(room), this);
}

static std::string lower(std::string s) {
    std::transform(s.begin(), s.end(), s.begin(),
                   [](unsigned char c) { return static_cast<char>(std::tolower(c)); });
    return s;
}

bool Moderator::blocked(const std::string& text) const {
    const std::string t = lower(text);
    for (const auto& w : blocked_)
        if (t.find(w) != std::string::npos)
            return true;
    return false;
}

void Moderator::onEvent(const Event& e) {
    if (e.kind != EventKind::Message || !blocked(e.text))
        return;
    ++removed_;
    const std::string room = e.topic.substr(5);
    log_.line(e.time, "moderator removed a message from " + e.from + " in " + room);

    Event notice;
    notice.kind = EventKind::Notice;
    notice.topic = e.topic;
    notice.from = label();
    notice.text = "a message from " + e.from + " was removed";
    notice.time = e.time;
    bus_.publish(notice);

    Event dm;
    dm.kind = EventKind::Direct;
    dm.topic = userTopic(e.from);
    dm.from = label();
    dm.text = "please keep " + room + " friendly";
    dm.time = e.time;
    bus_.publish(dm);
}

// ---- Concierge ------------------------------------------------------------

Concierge::~Concierge() {
    for (const auto& r : rooms_)
        bus_.unsubscribe(roomTopic(r), this);
}

void Concierge::watch(const std::string& room) {
    if (rooms_.insert(room).second)
        bus_.subscribe(roomTopic(room), this);
}

void Concierge::reply(const Event& to, const std::string& text) {
    Event r;
    r.kind = EventKind::Notice;
    r.topic = to.topic;
    r.from = label();
    r.text = text;
    r.time = to.time;
    log_.line(to.time, to.topic.substr(5) + " ! " + text);
    bus_.publish(r);
}

void Concierge::onEvent(const Event& e) {
    if (e.kind != EventKind::Message || e.text.empty() || e.text[0] != '!')
        return;
    const std::string room = e.topic.substr(5);
    if (e.text == "!who") {
        std::vector<std::string> names = roster_(room);
        std::sort(names.begin(), names.end());
        std::string list;
        for (const auto& n : names)
            list += (list.empty() ? "" : ", ") + n;
        reply(e, "in " + room + ": " + (list.empty() ? "nobody" : list));
    } else if (e.text == "!help") {
        reply(e, "commands: !who, !help");
    } else {
        reply(e, "unknown command " + e.text);
    }
}

}  // namespace chat
