// queue.h - blocking queues between threads.
//
// BlockingQueue<T, Store> is used for every hand-over between kiln's
// threads: runnable steps (scheduler -> workers), results (workers ->
// scheduler), rendered outputs (workers -> blob writer) and the free list
// of output buffers.  The Store decides the order in which items come out.
//
// A queue created with a capacity makes senders wait while it is full.
// recv() waits while the queue is empty; try_recv() never waits.  After
// close(), send() fails and receivers drain what is left.
#pragma once

#include <condition_variable>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <mutex>
#include <utility>
#include <vector>

namespace kiln {

// First in, first out.
template <class T>
class FifoStore {
public:
    void push(T v) { items_.push_back(std::move(v)); }
    T take()
    {
        T v = std::move(items_.front());
        items_.pop_front();
        return v;
    }
    bool empty() const { return items_.empty(); }
    std::size_t size() const { return items_.size(); }
    void reserve(std::size_t) {}

private:
    std::deque<T> items_;
};

// Best first: a binary heap ordered by T::before(const T&).
template <class T>
class HeapStore {
public:
    void push(T v)
    {
        heap_.push_back(std::move(v));
        std::size_t i = heap_.size() - 1;
        while (i > 0) {
            std::size_t parent = (i - 1) / 2;
            if (!heap_[i].before(heap_[parent]))
                break;
            std::swap(heap_[i], heap_[parent]);
            i = parent;
        }
    }

    T take()
    {
        T top = std::move(heap_.front());
        heap_.front() = std::move(heap_.back());
        heap_.pop_back();
        const std::size_t n = heap_.size();
        std::size_t i = 0;
        for (;;) {
            std::size_t best = i;
            std::size_t l = 2 * i + 1;
            std::size_t r = l + 1;
            if (l < n && heap_[l].before(heap_[best]))
                best = l;
            if (r < n && heap_[r].before(heap_[best]))
                best = r;
            if (best == i)
                break;
            std::swap(heap_[i], heap_[best]);
            i = best;
        }
        return top;
    }

    bool empty() const { return heap_.empty(); }
    std::size_t size() const { return heap_.size(); }
    void reserve(std::size_t n) { heap_.reserve(n); }

private:
    std::vector<T> heap_;
};

struct QueueStats {
    std::uint64_t sent = 0;
    std::uint64_t received = 0;
    std::uint64_t empty_waits = 0;   // recv() calls that found the queue empty
    std::uint64_t full_waits = 0;    // send() calls that found the queue full
    std::size_t high_water = 0;
};

template <class T, class Store = FifoStore<T>>
class BlockingQueue {
public:
    explicit BlockingQueue(std::size_t capacity = 0, std::size_t reserve = 0) : capacity_(capacity)
    {
        items_.reserve(reserve);
    }
    BlockingQueue(const BlockingQueue&) = delete;
    BlockingQueue& operator=(const BlockingQueue&) = delete;

    // Appends v, waiting while the queue is full.  Returns false (and drops
    // v) if the queue has been closed.
    bool send(T v)
    {
        std::unique_lock<std::mutex> lk(mu_);
        if (capacity_ != 0) {
            if (items_.size() >= capacity_ && !closed_)
                ++stats_.full_waits;
            ++senders_waiting_;
            not_full_.wait(lk, [this] { return closed_ || items_.size() < capacity_; });
            --senders_waiting_;
            sender_signalled_ = false;
        }
        if (closed_)
            return false;
        items_.push(std::move(v));
        ++stats_.sent;
        if (items_.size() > stats_.high_water)
            stats_.high_water = items_.size();
        wake_receiver();
        if (capacity_ != 0 && items_.size() < capacity_)
            wake_sender();
        return true;
    }

    // Takes the next item, waiting while the queue is empty.  Returns false
    // once the queue is closed and empty.
    bool recv(T& out)
    {
        std::unique_lock<std::mutex> lk(mu_);
        if (items_.empty() && !closed_)
            ++stats_.empty_waits;
        ++receivers_waiting_;
        not_empty_.wait(lk, [this] { return closed_ || !items_.empty(); });
        --receivers_waiting_;
        receiver_signalled_ = false;
        if (items_.empty())
            return false;
        out = items_.take();
        ++stats_.received;
        wake_sender();
        if (!items_.empty())
            wake_receiver();
        return true;
    }

    // Takes the next item if there is one.
    bool try_recv(T& out)
    {
        std::lock_guard<std::mutex> g(mu_);
        if (items_.empty())
            return false;
        out = items_.take();
        ++stats_.received;
        wake_sender();
        if (!items_.empty())
            wake_receiver();
        return true;
    }

    // Waits for at least one item, then moves every queued item to the end
    // of out.  Returns how many were moved; 0 once closed and empty.
    std::size_t recv_all(std::vector<T>& out)
    {
        std::unique_lock<std::mutex> lk(mu_);
        if (items_.empty() && !closed_)
            ++stats_.empty_waits;
        ++receivers_waiting_;
        not_empty_.wait(lk, [this] { return closed_ || !items_.empty(); });
        --receivers_waiting_;
        receiver_signalled_ = false;
        std::size_t n = 0;
        while (!items_.empty()) {
            out.push_back(items_.take());
            ++n;
        }
        stats_.received += n;
        if (n != 0)
            wake_sender();
        return n;
    }

    void close()
    {
        std::lock_guard<std::mutex> g(mu_);
        closed_ = true;
        if (receivers_waiting_ > 0)
            not_empty_.notify_all();
        if (senders_waiting_ > 0)
            not_full_.notify_all();
    }

    std::size_t size() const
    {
        std::lock_guard<std::mutex> g(mu_);
        return items_.size();
    }

    QueueStats stats() const
    {
        std::lock_guard<std::mutex> g(mu_);
        return stats_;
    }

private:
    // Called with mu_ held.
    void wake_receiver()
    {
        if (receivers_waiting_ > 0 && !receiver_signalled_) {
            receiver_signalled_ = true;
            not_empty_.notify_one();
        }
    }

    void wake_sender()
    {
        if (senders_waiting_ > 0 && !sender_signalled_) {
            sender_signalled_ = true;
            not_full_.notify_one();
        }
    }

    const std::size_t capacity_;
    mutable std::mutex mu_;
    std::condition_variable not_empty_;
    std::condition_variable not_full_;
    Store items_;
    bool closed_ = false;
    unsigned receivers_waiting_ = 0;
    bool receiver_signalled_ = false;
    unsigned senders_waiting_ = 0;
    bool sender_signalled_ = false;
    QueueStats stats_;
};

} // namespace kiln
