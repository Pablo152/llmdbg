// writer.cpp - content-addressed blob table fed by the workers.
#include "writer.h"

#include "crc32c.h"

#include <cstring>

namespace kiln {

BlobWriter::BlobWriter(BlockingQueue<Record>& in, BufferPool& buffers) : in_(in), buffers_(buffers)
{
}

void BlobWriter::store(const Record& r)
{
    std::uint32_t crc = crc32c(0, r.buffer->data(), r.size);
    ++records_;
    auto ins = blobs_.try_emplace(r.hash);
    BlobInfo& b = ins.first->second;
    if (ins.second) {
        b.size = r.size;
        b.crc = crc;
        bytes_ += r.size;
    } else if (b.size != r.size || b.crc != crc) {
        // Same hash, different bytes.
        ++mismatches_;
    }
    ++b.refs;
    buffers_.release(r.buffer);
}

void BlobWriter::run()
{
    Record r;
    while (in_.recv(r)) {
        store(r);
        // Store whatever else has queued up before waiting again.
        while (in_.try_recv(r))
            store(r);
    }
}

std::uint32_t BlobWriter::digest() const
{
    std::uint32_t crc = 0;
    for (const auto& kv : blobs_) {
        unsigned char rec[28];
        std::memcpy(rec, &kv.first.lo, 8);
        std::memcpy(rec + 8, &kv.first.hi, 8);
        std::memcpy(rec + 16, &kv.second.size, 8);
        std::memcpy(rec + 24, &kv.second.crc, 4);
        crc = crc32c(crc, rec, sizeof rec);
    }
    return crc;
}

} // namespace kiln
