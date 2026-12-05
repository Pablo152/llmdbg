#pragma once

#include <cstddef>
#include <cstdint>
#include <deque>
#include <set>
#include <string>
#include <vector>

#include "bus.h"
#include "transcript.h"

namespace chat {

// What survives of a session that was closed by the server, so that a
// reconnect shortly afterwards can resume where the user left off.
struct ParkedState {
    uint64_t since = 0;
    std::set<std::string> rooms;
    std::deque<std::string> unread;
};

// One connected user.  A session is subscribed to its own direct-message
// topic for its whole life and to the topic of every room it is in.
class Session : public Subscriber {
public:
    Session(int id, std::string user, EventBus& bus, Transcript& log, uint64_t now);
    ~Session() override;

    Session(const Session&) = delete;
    Session& operator=(const Session&) = delete;

    void onEvent(const Event& e) override;
    std::string label() const override;

    void join(const std::string& room);
    void leave(const std::string& room);
    bool inRoom(const std::string& room) const { return rooms_.count(room) != 0; }
    const std::set<std::string>& rooms() const { return rooms_; }

    // Hands the session's resumable state over; called right before the
    // server closes the session.
    ParkedState park(uint64_t now);
    void restore(ParkedState&& state);

    std::vector<std::string> drain(std::size_t max);

    void touch(uint64_t now) { lastActive_ = now; }
    uint64_t lastActive() const { return lastActive_; }
    uint64_t connectedAt() const { return connectedAt_; }
    const std::string& user() const { return user_; }
    int id() const { return id_; }
    std::size_t received() const { return received_; }
    std::size_t unread() const { return inbox_.size(); }
    std::size_t dropped() const { return dropped_; }

private:
    void deliver(std::string line, uint64_t now);

    static constexpr std::size_t kInboxLimit = 32;

    int id_;
    std::string user_;
    EventBus& bus_;
    Transcript& log_;
    std::set<std::string> rooms_;
    std::deque<std::string> inbox_;
    uint64_t connectedAt_;
    uint64_t lastActive_;
    std::size_t received_ = 0;
    std::size_t dropped_ = 0;
    std::size_t mentions_ = 0;
    char status_[48] = "online";
};

}  // namespace chat
