#include "session.h"

#include <cstring>
#include <utility>

namespace chat {

Session::Session(int id, std::string user, EventBus& bus, Transcript& log, uint64_t now)
    : id_(id), user_(std::move(user)), bus_(bus), log_(log), connectedAt_(now),
      lastActive_(now) {
    bus_.subscribe(userTopic(user_), this);
}

Session::~Session() {
    for (const auto& room : rooms_)
        bus_.unsubscribe(roomTopic(room), this);
    bus_.unsubscribe(userTopic(user_), this);
}

std::string Session::label() const {
    return "session#" + std::to_string(id_) + "(" + user_ + ")";
}

void Session::join(const std::string& room) {
    if (rooms_.insert(room).second)
        bus_.subscribe(roomTopic(room), this);
}

void Session::leave(const std::string& room) {
    if (rooms_.erase(room))
        bus_.unsubscribe(roomTopic(room), this);
}

void Session::deliver(std::string line, uint64_t now) {
    if (inbox_.size() == kInboxLimit) {
        inbox_.pop_front();
        if (dropped_++ == 0)
            log_.line(now, user_ + "'s inbox is full, dropping the oldest lines");
    }
    inbox_.push_back(std::move(line));
}

void Session::onEvent(const Event& e) {
    if (e.from == user_)
        return;  // the sender already has its own copy
    ++received_;
    switch (e.kind) {
    case EventKind::Message:
        if (e.text.find("@" + user_) != std::string::npos)
            ++mentions_;
        deliver(e.topic.substr(5) + " <" + e.from + "> " + e.text, e.time);
        break;
    case EventKind::Direct:
        deliver("dm <" + e.from + "> " + e.text, e.time);
        break;
    case EventKind::Joined:
        deliver(e.topic.substr(5) + " * " + e.from + " joined", e.time);
        break;
    case EventKind::Left:
        deliver(e.topic.substr(5) + " * " + e.from + " left" +
                    (e.text.empty() ? "" : " (" + e.text + ")"),
                e.time);
        break;
    case EventKind::Notice:
        deliver(e.topic.substr(5) + " ! " + e.text, e.time);
        break;
    }
}

ParkedState Session::park(uint64_t now) {
    ParkedState p;
    p.since = now;
    p.rooms = std::move(rooms_);
    p.unread = std::move(inbox_);
    std::strncpy(status_, "parked", sizeof status_ - 1);
    return p;
}

void Session::restore(ParkedState&& state) {
    for (const auto& room : state.rooms)
        join(room);
    for (auto& line : state.unread)
        deliver(std::move(line), state.since);
}

std::vector<std::string> Session::drain(std::size_t max) {
    std::vector<std::string> out;
    while (!inbox_.empty() && out.size() < max) {
        out.push_back(std::move(inbox_.front()));
        inbox_.pop_front();
    }
    return out;
}

}  // namespace chat
