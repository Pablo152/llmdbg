#include "bus.h"

#include <algorithm>
#include <stdexcept>

namespace chat {

const char* kindName(EventKind k) {
    switch (k) {
    case EventKind::Message: return "message";
    case EventKind::Direct: return "direct";
    case EventKind::Joined: return "joined";
    case EventKind::Left: return "left";
    case EventKind::Notice: return "notice";
    }
    return "?";
}

void EventBus::subscribe(const std::string& topic, Subscriber* s) {
    auto& subs = topics_[topic];
    if (std::find(subs.begin(), subs.end(), s) == subs.end())
        subs.push_back(s);
}

void EventBus::unsubscribe(const std::string& topic, Subscriber* s) {
    auto it = topics_.find(topic);
    if (it == topics_.end())
        return;
    auto& subs = it->second;
    subs.erase(std::remove(subs.begin(), subs.end(), s), subs.end());
    if (subs.empty())
        topics_.erase(it);
}

std::size_t EventBus::subscriberCount(const std::string& topic) const {
    auto it = topics_.find(topic);
    return it == topics_.end() ? 0 : it->second.size();
}

void EventBus::publish(const Event& e) {
    auto it = topics_.find(e.topic);
    ++published_;
    if (it == topics_.end())
        return;
    if (depth_ >= 8)
        throw std::runtime_error("event loop: publish nested too deeply on " + e.topic);

    // Handlers may publish, subscribe or unsubscribe while we deliver, so
    // walk a snapshot of the current subscribers.
    const std::vector<Subscriber*> snapshot = it->second;
    ++depth_;
    maxDepth_ = std::max(maxDepth_, depth_);
    for (Subscriber* s : snapshot) {
        s->onEvent(e);
        ++delivered_;
    }
    --depth_;
}

}  // namespace chat
