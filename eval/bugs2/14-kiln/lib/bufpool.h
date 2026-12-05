// bufpool.h - a fixed set of output buffers shared by the workers.
//
// A worker renders a step's output into a buffer and hands the buffer to the
// writer thread, which gives it back once the output has been recorded.  The
// fixed number of buffers bounds the memory held by outputs in flight.
#pragma once

#include "queue.h"

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <vector>

namespace kiln {

struct Buffer {
    std::uint32_t index = 0;   // position in the pool
    std::size_t length = 0;    // bytes in use
    std::vector<std::uint8_t> bytes;

    std::uint8_t* data() { return bytes.data(); }
    const std::uint8_t* data() const { return bytes.data(); }
    std::size_t capacity() const { return bytes.size(); }
};

class BufferPool {
public:
    BufferPool(std::size_t count, std::size_t capacity);
    BufferPool(const BufferPool&) = delete;
    BufferPool& operator=(const BufferPool&) = delete;

    // Takes a free buffer, waiting while all of them are in use.
    Buffer* acquire();
    void release(Buffer* b);

    std::size_t count() const { return all_.size(); }
    std::size_t buffer_capacity() const { return capacity_; }
    std::size_t free_count() const { return free_.size(); }
    std::uint64_t waits() const { return waits_.load(std::memory_order_relaxed); }

private:
    const std::size_t capacity_;
    std::vector<std::unique_ptr<Buffer>> all_;
    BlockingQueue<Buffer*> free_;
    std::atomic<std::uint64_t> waits_{0};
};

} // namespace kiln
