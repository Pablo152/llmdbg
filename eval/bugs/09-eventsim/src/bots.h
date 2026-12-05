#pragma once

#include <cstddef>
#include <functional>
#include <map>
#include <set>
#include <string>
#include <vector>

#include "bus.h"
#include "transcript.h"

namespace chat {

// Counts traffic per room.  Watches every room the server creates.
class AuditLog : public Subscriber {
public:
    explicit AuditLog(EventBus& bus) : bus_(bus) {}
    ~AuditLog() override;

    void watch(const std::string& room);
    void onEvent(const Event& e) override;
    std::string label() const override { return "audit"; }
    void report(Transcript& log) const;

private:
    struct Counts {
        std::size_t messages = 0, joins = 0, leaves = 0, notices = 0;
        std::set<std::string> speakers;
    };
    EventBus& bus_;
    std::map<std::string, Counts> rooms_;
};

// Removes messages that contain blocked words: posts a notice to the room
// and a direct message to the sender.
class Moderator : public Subscriber {
public:
    Moderator(EventBus& bus, Transcript& log, std::vector<std::string> blocked)
        : bus_(bus), log_(log), blocked_(std::move(blocked)) {}
    ~Moderator() override;

    void watch(const std::string& room);
    void onEvent(const Event& e) override;
    std::string label() const override { return "moderator"; }
    std::size_t removed() const { return removed_; }

private:
    bool blocked(const std::string& text) const;

    EventBus& bus_;
    Transcript& log_;
    std::vector<std::string> blocked_;
    std::set<std::string> rooms_;
    std::size_t removed_ = 0;
};

// Answers "!who" and "!help" in rooms.
class Concierge : public Subscriber {
public:
    using Roster = std::function<std::vector<std::string>(const std::string& room)>;

    Concierge(EventBus& bus, Transcript& log, Roster roster)
        : bus_(bus), log_(log), roster_(std::move(roster)) {}
    ~Concierge() override;

    void watch(const std::string& room);
    void onEvent(const Event& e) override;
    std::string label() const override { return "concierge"; }

private:
    void reply(const Event& to, const std::string& text);

    EventBus& bus_;
    Transcript& log_;
    Roster roster_;
    std::set<std::string> rooms_;
};

}  // namespace chat
