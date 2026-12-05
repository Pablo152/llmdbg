// One-shot timers on the simulated clock.
#pragma once

#include "clock.h"

#include <functional>
#include <unordered_set>
#include <vector>

using TimerId = uint64_t;

class TimerQueue;

// Owns a scheduled callback: the callback is cancelled when the handle is
// destroyed, reset, or assigned a new timer.
class TimerHandle {
public:
    TimerHandle() = default;
    TimerHandle(TimerQueue* q, TimerId id) : q_(q), id_(id) {}
    TimerHandle(TimerHandle&& o) noexcept : q_(o.q_), id_(o.id_)
    {
        o.q_ = nullptr;
        o.id_ = 0;
    }
    TimerHandle& operator=(TimerHandle&& o) noexcept
    {
        if (this != &o) {
            reset();
            q_ = o.q_;
            id_ = o.id_;
            o.q_ = nullptr;
            o.id_ = 0;
        }
        return *this;
    }
    TimerHandle(const TimerHandle&) = delete;
    TimerHandle& operator=(const TimerHandle&) = delete;
    ~TimerHandle() { reset(); }

    void reset();
    bool pending() const;
    TimerId id() const { return id_; }

private:
    TimerQueue* q_ = nullptr;
    TimerId id_ = 0;
};

class TimerQueue {
public:
    explicit TimerQueue(SimClock& clock) : clock_(clock) {}
    TimerQueue(const TimerQueue&) = delete;
    TimerQueue& operator=(const TimerQueue&) = delete;

    TimerHandle at(Ts due, std::function<void()> fn);
    TimerHandle after(Ts delay, std::function<void()> fn) { return at(clock_.now() + delay, std::move(fn)); }
    // A timer nobody needs to cancel.
    void post(Ts due, std::function<void()> fn);

    bool cancel(TimerId id);
    bool pending(TimerId id) const { return live_.count(id) != 0; }

    // Runs every callback due at or before t in (due time, scheduling order)
    // and leaves the clock at t. Callbacks may schedule or cancel timers.
    size_t run_until(Ts t);
    // Due time of the earliest live timer, or -1.
    Ts next_due();

    Ts now() const { return clock_.now(); }
    size_t live() const { return live_.size(); }
    uint64_t fired() const { return fired_; }
    uint64_t cancelled() const { return cancelled_; }
    uint64_t scheduled() const { return next_id_ - 1; }
    // Id of the timer whose callback is running, 0 outside callbacks.
    TimerId firing() const { return firing_; }

private:
    struct Entry {
        Ts due;
        TimerId id;
        std::function<void()> fn;
    };
    struct Later {
        bool operator()(const Entry& a, const Entry& b) const
        {
            return a.due != b.due ? a.due > b.due : a.id > b.id;
        }
    };

    TimerId schedule(Ts due, std::function<void()> fn);
    void prune();

    SimClock& clock_;
    std::vector<Entry> heap_;
    std::unordered_set<TimerId> live_;
    TimerId next_id_ = 1;
    TimerId firing_ = 0;
    uint64_t fired_ = 0;
    uint64_t cancelled_ = 0;
};
