// Callback lists with scoped connections.
#pragma once

#include <cstdint>
#include <functional>
#include <vector>

class SignalBase {
public:
    virtual void disconnect(uint64_t id) = 0;

protected:
    SignalBase() = default;
    ~SignalBase() = default;
};

// Keeps one callback connected; disconnects it when destroyed or reassigned.
class Subscription {
public:
    Subscription() = default;
    Subscription(SignalBase* sig, uint64_t id) : sig_(sig), id_(id) {}
    Subscription(Subscription&& o) noexcept : sig_(o.sig_), id_(o.id_)
    {
        o.sig_ = nullptr;
        o.id_ = 0;
    }
    Subscription& operator=(Subscription&& o) noexcept
    {
        if (this != &o) {
            reset();
            sig_ = o.sig_;
            id_ = o.id_;
            o.sig_ = nullptr;
            o.id_ = 0;
        }
        return *this;
    }
    Subscription(const Subscription&) = delete;
    Subscription& operator=(const Subscription&) = delete;
    ~Subscription() { reset(); }

    void reset()
    {
        if (sig_ != nullptr)
            sig_->disconnect(id_);
        sig_ = nullptr;
        id_ = 0;
    }
    bool connected() const { return sig_ != nullptr; }

private:
    SignalBase* sig_ = nullptr;
    uint64_t id_ = 0;
};

template <class... A>
class Signal final : public SignalBase {
public:
    using Fn = std::function<void(A...)>;

    Signal() = default;
    Signal(const Signal&) = delete;
    Signal& operator=(const Signal&) = delete;

    Subscription connect(Fn fn)
    {
        uint64_t id = next_id_++;
        // Callbacks connected while the signal is being emitted take effect
        // with the next emission.
        (depth_ ? pending_ : slots_).push_back(Slot{id, false, std::move(fn)});
        return Subscription(this, id);
    }

    void emit(A... args)
    {
        depth_++;
        for (size_t i = 0; i < slots_.size(); i++) {
            if (!slots_[i].dead)
                slots_[i].fn(args...);
        }
        if (--depth_ == 0)
            settle();
        emitted_++;
    }

    void disconnect(uint64_t id) override
    {
        for (auto* v : {&slots_, &pending_}) {
            for (size_t i = 0; i < v->size(); i++) {
                if ((*v)[i].id == id) {
                    if (depth_)
                        (*v)[i].dead = true; // the callback may be running
                    else
                        v->erase(v->begin() + long(i));
                    return;
                }
            }
        }
    }

    size_t size() const { return slots_.size() + pending_.size(); }
    uint64_t emitted() const { return emitted_; }

private:
    struct Slot {
        uint64_t id;
        bool dead;
        Fn fn;
    };

    void settle()
    {
        size_t out = 0;
        for (size_t i = 0; i < slots_.size(); i++) {
            if (!slots_[i].dead) {
                if (out != i)
                    slots_[out] = std::move(slots_[i]);
                out++;
            }
        }
        slots_.resize(out);
        for (auto& s : pending_)
            if (!s.dead)
                slots_.push_back(std::move(s));
        pending_.clear();
    }

    std::vector<Slot> slots_;
    std::vector<Slot> pending_;
    uint64_t next_id_ = 1;
    int depth_ = 0;
    uint64_t emitted_ = 0;
};
