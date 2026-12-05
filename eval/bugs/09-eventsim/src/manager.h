#pragma once

#include <cstddef>
#include <cstdint>
#include <functional>
#include <map>
#include <memory>
#include <string>
#include <vector>

#include "bus.h"
#include "session.h"
#include "transcript.h"

namespace chat {

struct ServerConfig {
    uint64_t idleTimeout = 300;   // seconds without activity before a session is closed
    uint64_t resumeGrace = 600;   // how long a closed session's state is kept
};

// Owns the sessions and turns client requests into bus traffic.
class SessionManager {
public:
    using RoomHook = std::function<void(const std::string& room)>;

    SessionManager(EventBus& bus, Transcript& log, ServerConfig cfg)
        : bus_(bus), log_(log), cfg_(cfg) {}

    // Called the first time a room is used, so bots can start watching it.
    void onNewRoom(RoomHook hook) { roomHooks_.push_back(std::move(hook)); }

    bool connect(const std::string& user, uint64_t now);
    bool disconnect(const std::string& user, uint64_t now);
    bool join(const std::string& user, const std::string& room, uint64_t now);
    bool leave(const std::string& user, const std::string& room, uint64_t now);
    bool say(const std::string& user, const std::string& room, const std::string& text,
             uint64_t now);
    bool direct(const std::string& from, const std::string& to, const std::string& text,
                uint64_t now);
    bool read(const std::string& user, std::size_t max, uint64_t now);
    void tick(uint64_t now);

    std::vector<std::string> roster(const std::string& room) const;
    std::size_t active() const { return sessions_.size(); }
    std::size_t parked() const { return parked_.size(); }
    std::size_t reaped() const { return reaped_; }
    std::size_t resumed() const { return resumed_; }

private:
    Session* find(const std::string& user);
    void ensureRoom(const std::string& room);
    void announce(const std::string& room, EventKind kind, const std::string& user,
                  const std::string& text, uint64_t now);
    void reapIdle(uint64_t now);
    void expireParked(uint64_t now);

    EventBus& bus_;
    Transcript& log_;
    ServerConfig cfg_;
    std::map<int, std::unique_ptr<Session>> sessions_;
    std::map<std::string, int> byUser_;
    std::map<std::string, ParkedState> parked_;
    std::map<std::string, bool> rooms_;
    std::vector<RoomHook> roomHooks_;
    int nextId_ = 1;
    std::size_t reaped_ = 0;
    std::size_t resumed_ = 0;
};

}  // namespace chat
