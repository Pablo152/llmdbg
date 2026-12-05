#pragma once

#include <cstdint>
#include <string>

namespace chat {

enum class EventKind { Message, Direct, Joined, Left, Notice };

struct Event {
    EventKind kind = EventKind::Message;
    std::string topic;   // "room:<name>" or "user:<name>"
    std::string from;    // user name, or a bot's name
    std::string text;
    uint64_t time = 0;
};

inline std::string roomTopic(const std::string& room) { return "room:" + room; }
inline std::string userTopic(const std::string& user) { return "user:" + user; }

const char* kindName(EventKind k);

}  // namespace chat
