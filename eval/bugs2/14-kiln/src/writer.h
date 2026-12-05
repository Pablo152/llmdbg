// writer.h - the blob writer thread.
//
// Workers hand rendered outputs to the writer, which checksums them, files
// them in a content-addressed table and returns the buffer to the pool.
#pragma once

#include "actions.h"
#include "bufpool.h"
#include "queue.h"
#include "hash.h"

#include <cstdint>
#include <map>

namespace kiln {

struct BlobInfo {
    std::uint64_t size = 0;
    std::uint32_t crc = 0;
    std::uint32_t refs = 0;
};

class BlobWriter {
public:
    BlobWriter(BlockingQueue<Record>& in, BufferPool& buffers);

    // Thread body: stores records until the queue is closed and empty.
    void run();

    // The following are meant for after the thread has been joined.
    std::size_t blobs() const { return blobs_.size(); }
    std::uint64_t bytes() const { return bytes_; }
    std::uint64_t records() const { return records_; }
    std::uint64_t mismatches() const { return mismatches_; }
    // CRC-32C over the blob table in hash order.
    std::uint32_t digest() const;

private:
    void store(const Record& r);

    BlockingQueue<Record>& in_;
    BufferPool& buffers_;
    std::map<Hash128, BlobInfo> blobs_;
    std::uint64_t bytes_ = 0;
    std::uint64_t records_ = 0;
    std::uint64_t mismatches_ = 0;
};

} // namespace kiln
