#include "manager.h"

#include <utility>

namespace chat {

Session* SessionManager::find(const std::string& user) {
    auto it = byUser_.find(user);
    if (it == byUser_.end())
        return nullptr;
    auto s = sessions_.find(it->second);
    return s == sessions_.end() ? nullptr : s->second.get();
}

void SessionManager::ensureRoom(const std::string& room) {
    if (rooms_.emplace(room, true).second)
        for (auto& hook : roomHooks_)
            hook(room);
}

void SessionManager::announce(const std::string& room, EventKind kind,
                              const std::string& user, const std::string& text,
                              uint64_t now) {
    Event e;
    e.kind = kind;
    e.topic = roomTopic(room);
    e.from = user;
    e.text = text;
    e.time = now;
    bus_.publish(e);
}

bool SessionManager::connect(const std::string& user, uint64_t now) {
    if (find(user)) {
        log_.line(now, "refused second connection for " + user);
        return false;
    }
    const int id = nextId_++;
    auto session = std::make_unique<Session>(id, user, bus_, log_, now);
    Session* s = session.get();
    sessions_.emplace(id, std::move(session));
    byUser_[user] = id;

    auto parked = parked_.find(user);
    if (parked != parked_.end()) {
        ParkedState state = std::move(parked->second);
        parked_.erase(parked);
        const std::size_t unread = state.unread.size();
        s->restore(std::move(state));
        ++resumed_;
        log_.line(now, user + " connected (session " + std::to_string(id) + ", resumed " +
                           std::to_string(s->rooms().size()) + " rooms, " +
                           std::to_string(unread) + " unread)");
        for (const auto& room : s->rooms())
            announce(room, EventKind::Joined, user, "", now);
    } else {
        log_.line(now, user + " connected (session " + std::to_string(id) + ")");
    }
    return true;
}

bool SessionManager::disconnect(const std::string& user, uint64_t now) {
    Session* s = find(user);
    if (!s)
        return false;
    const int id = s->id();
    const std::set<std::string> rooms = s->rooms();
    for (const auto& room : rooms)
        announce(room, EventKind::Left, user, "", now);
    log_.line(now, user + " disconnected after " + std::to_string(now - s->connectedAt()) +
                       "s, " + std::to_string(s->received()) + " events received");
    byUser_.erase(user);
    sessions_.erase(id);
    return true;
}

bool SessionManager::join(const std::string& user, const std::string& room, uint64_t now) {
    Session* s = find(user);
    if (!s)
        return false;
    s->touch(now);
    if (s->inRoom(room))
        return true;
    ensureRoom(room);
    s->join(room);
    log_.line(now, user + " joined " + room);
    announce(room, EventKind::Joined, user, "", now);
    return true;
}

bool SessionManager::leave(const std::string& user, const std::string& room, uint64_t now) {
    Session* s = find(user);
    if (!s || !s->inRoom(room))
        return false;
    s->touch(now);
    s->leave(room);
    log_.line(now, user + " left " + room);
    announce(room, EventKind::Left, user, "", now);
    return true;
}

bool SessionManager::say(const std::string& user, const std::string& room,
                         const std::string& text, uint64_t now) {
    Session* s = find(user);
    if (!s || !s->inRoom(room))
        return false;
    s->touch(now);
    log_.line(now, room + " <" + user + "> " + text);
    announce(room, EventKind::Message, user, text, now);
    return true;
}

bool SessionManager::direct(const std::string& from, const std::string& to,
                            const std::string& text, uint64_t now) {
    Session* s = find(from);
    if (!s)
        return false;
    s->touch(now);
    Event e;
    e.kind = EventKind::Direct;
    e.topic = userTopic(to);
    e.from = from;
    e.text = text;
    e.time = now;
    log_.line(now, "dm " + from + " -> " + to + ": " + text);
    if (bus_.subscriberCount(e.topic) == 0)
        log_.line(now, "  (" + to + " is offline, message dropped)");
    bus_.publish(e);
    return true;
}

bool SessionManager::read(const std::string& user, std::size_t max, uint64_t now) {
    Session* s = find(user);
    if (!s)
        return false;
    s->touch(now);
    const std::size_t total = s->unread();
    std::vector<std::string> lines = s->drain(max);
    log_.line(now, user + " reads " + std::to_string(lines.size()) + " of " +
                       std::to_string(total) + " unread");
    for (const auto& l : lines)
        log_.raw("          | " + l);
    return true;
}

std::vector<std::string> SessionManager::roster(const std::string& room) const {
    std::vector<std::string> names;
    for (const auto& kv : sessions_)
        if (kv.second->inRoom(room))
            names.push_back(kv.second->user());
    return names;
}

void SessionManager::reapIdle(uint64_t now) {
    for (auto it = sessions_.begin(); it != sessions_.end();) {
        Session& s = *it->second;
        if (now - s.lastActive() < cfg_.idleTimeout) {
            ++it;
            continue;
        }
        const std::string user = s.user();
        log_.line(now, user + " timed out after " + std::to_string(now - s.lastActive()) +
                           "s idle");
        ParkedState state = s.park(now);
        for (const auto& room : state.rooms)
            announce(room, EventKind::Left, user, "idle", now);
        parked_[user] = std::move(state);
        byUser_.erase(user);
        it = sessions_.erase(it);
        ++reaped_;
    }
}

void SessionManager::expireParked(uint64_t now) {
    for (auto it = parked_.begin(); it != parked_.end();) {
        if (now - it->second.since >= cfg_.resumeGrace) {
            log_.line(now, "dropped resumable state of " + it->first);
            it = parked_.erase(it);
        } else {
            ++it;
        }
    }
}

void SessionManager::tick(uint64_t now) {
    reapIdle(now);
    expireParked(now);
}

}  // namespace chat
