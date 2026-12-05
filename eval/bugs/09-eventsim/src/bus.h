#pragma once

#include <cstddef>
#include <map>
#include <string>
#include <vector>

#include "event.h"

namespace chat {

class Subscriber {
public:
    virtual ~Subscriber() = default;
    virtual void onEvent(const Event& e) = 0;
    virtual std::string label() const = 0;
};

// Topic-based publish/subscribe.  The bus does not own subscribers; whoever
// subscribes an object must unsubscribe it before destroying it.
class EventBus {
public:
    void subscribe(const std::string& topic, Subscriber* s);
    void unsubscribe(const std::string& topic, Subscriber* s);
    void publish(const Event& e);

    std::size_t subscriberCount(const std::string& topic) const;
    std::size_t topicCount() const { return topics_.size(); }
    std::size_t published() const { return published_; }
    std::size_t delivered() const { return delivered_; }
    std::size_t maxDepth() const { return maxDepth_; }

private:
    std::map<std::string, std::vector<Subscriber*>> topics_;
    std::size_t published_ = 0;
    std::size_t delivered_ = 0;
    std::size_t depth_ = 0;
    std::size_t maxDepth_ = 0;
};

}  // namespace chat
