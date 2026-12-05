// bufpool.cpp - fixed pool of output buffers.
#include "bufpool.h"

#include <cassert>

namespace kiln {

BufferPool::BufferPool(std::size_t count, std::size_t capacity) : capacity_(capacity)
{
    all_.reserve(count);
    for (std::size_t i = 0; i < count; ++i) {
        auto b = std::make_unique<Buffer>();
        b->index = static_cast<std::uint32_t>(i);
        b->bytes.assign(capacity, 0);
        free_.send(b.get());
        all_.push_back(std::move(b));
    }
}

Buffer* BufferPool::acquire()
{
    Buffer* b = nullptr;
    if (!free_.try_recv(b)) {
        // Every buffer is being filled or is waiting for the writer.
        waits_.fetch_add(1, std::memory_order_relaxed);
        free_.recv(b);
    }
    b->length = 0;
    return b;
}

void BufferPool::release(Buffer* b)
{
    assert(b != nullptr && b->index < all_.size() && all_[b->index].get() == b);
    free_.send(b);
}

} // namespace kiln
