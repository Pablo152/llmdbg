// Fixed-size object pool with stable addresses.
//
// Objects are carved from 4096-slot chunks that are never freed or moved
// while the pool lives, so a pointer to a live object stays valid until the
// object is destroyed. Freed slots are reused most-recently-freed first.
#pragma once

#include <cstddef>
#include <memory>
#include <new>
#include <utility>
#include <vector>

template <class T>
class SlabPool {
public:
    static constexpr size_t kChunk = 4096;

    SlabPool() = default;
    SlabPool(const SlabPool&) = delete;
    SlabPool& operator=(const SlabPool&) = delete;
    ~SlabPool()
    {
        // Every object must have been destroyed by its owner.
        for (auto& c : chunks_)
            ::operator delete(c, std::align_val_t(alignof(Slot)));
    }

    template <class... Args>
    T* create(Args&&... args)
    {
        Slot* s = free_;
        if (s != nullptr) {
            free_ = s->next;
        } else {
            if (used_ == kChunk || chunks_.empty()) {
                chunks_.push_back(static_cast<Slot*>(
                    ::operator new(sizeof(Slot) * kChunk, std::align_val_t(alignof(Slot)))));
                used_ = 0;
            }
            s = &chunks_.back()[used_++];
        }
        T* obj = ::new (static_cast<void*>(s->storage)) T(std::forward<Args>(args)...);
        ++live_;
        if (live_ > peak_)
            peak_ = live_;
        return obj;
    }

    void destroy(T* obj)
    {
        obj->~T();
        Slot* s = reinterpret_cast<Slot*>(obj);
        s->next = free_;
        free_ = s;
        --live_;
    }

    size_t live() const { return live_; }
    size_t peak() const { return peak_; }

private:
    union Slot {
        Slot* next;
        alignas(T) unsigned char storage[sizeof(T)];
    };

    std::vector<Slot*> chunks_;
    size_t used_ = 0;
    Slot* free_ = nullptr;
    size_t live_ = 0;
    size_t peak_ = 0;
};
