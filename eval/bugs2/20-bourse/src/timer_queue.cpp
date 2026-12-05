#include "timer_queue.h"

#include <algorithm>

void TimerHandle::reset()
{
    if (q_ != nullptr && id_ != 0)
        q_->cancel(id_);
    q_ = nullptr;
    id_ = 0;
}

bool TimerHandle::pending() const
{
    return q_ != nullptr && q_->pending(id_);
}

TimerId TimerQueue::schedule(Ts due, std::function<void()> fn)
{
    TimerId id = next_id_++;
    if (due < clock_.now())
        due = clock_.now();
    heap_.push_back(Entry{due, id, std::move(fn)});
    std::push_heap(heap_.begin(), heap_.end(), Later());
    live_.insert(id);
    return id;
}

TimerHandle TimerQueue::at(Ts due, std::function<void()> fn)
{
    return TimerHandle(this, schedule(due, std::move(fn)));
}

void TimerQueue::post(Ts due, std::function<void()> fn)
{
    // Already due and no callback running: nothing to wait for. Inside a
    // callback, run_until picks it up after that callback.
    if (due <= clock_.now() && firing_ == 0) {
        fn();
        return;
    }
    schedule(due, std::move(fn));
}

bool TimerQueue::cancel(TimerId id)
{
    if (live_.erase(id) == 0)
        return false;
    ++cancelled_;
    // Cancelled entries stay in the heap until they reach the top.
    if (heap_.size() > 1024 && heap_.size() > 4 * live_.size())
        prune();
    return true;
}

// Drops cancelled entries from the heap in one pass.
void TimerQueue::prune()
{
    auto dead = [this](const Entry& e) { return live_.count(e.id) == 0; };
    heap_.erase(std::remove_if(heap_.begin(), heap_.end(), dead), heap_.end());
    std::make_heap(heap_.begin(), heap_.end(), Later());
}

size_t TimerQueue::run_until(Ts t)
{
    size_t n = 0;
    while (!heap_.empty() && heap_.front().due <= t) {
        std::pop_heap(heap_.begin(), heap_.end(), Later());
        Entry e = std::move(heap_.back());
        heap_.pop_back();
        if (live_.erase(e.id) == 0)
            continue;
        clock_.advance_to(e.due);
        firing_ = e.id;
        e.fn();
        firing_ = 0;
        ++fired_;
        ++n;
    }
    clock_.advance_to(t);
    return n;
}

Ts TimerQueue::next_due()
{
    while (!heap_.empty() && live_.count(heap_.front().id) == 0) {
        std::pop_heap(heap_.begin(), heap_.end(), Later());
        heap_.pop_back();
    }
    return heap_.empty() ? -1 : heap_.front().due;
}
