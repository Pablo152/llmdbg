#include "lz.h"

namespace {

bool read_length(const uint8_t *&ip, const uint8_t *end, size_t *len)
{
    for (;;) {
        if (ip >= end)
            return false;
        uint8_t b = *ip++;
        *len += b;
        if (b != 255)
            return true;
    }
}

} // namespace

bool lz_decompress(const uint8_t *in, size_t len, size_t raw_size, std::vector<uint8_t> *out,
                   std::string *err)
{
    const uint8_t *ip = in;
    const uint8_t *end = in + len;
    out->clear();
    out->reserve(raw_size);
    while (ip < end) {
        uint8_t token = *ip++;
        size_t lit = token >> 4;
        if (lit == 15 && !read_length(ip, end, &lit)) {
            *err = "truncated literal length";
            return false;
        }
        if (static_cast<size_t>(end - ip) < lit || out->size() + lit > raw_size) {
            *err = "literal run out of bounds";
            return false;
        }
        out->insert(out->end(), ip, ip + lit);
        ip += lit;
        if (ip == end)
            break;
        if (end - ip < 2) {
            *err = "truncated match offset";
            return false;
        }
        size_t offset = ip[0] | (static_cast<size_t>(ip[1]) << 8);
        ip += 2;
        size_t mlen = (token & 15u) + 4;
        if ((token & 15u) == 15 && !read_length(ip, end, &mlen)) {
            *err = "truncated match length";
            return false;
        }
        if (offset == 0 || offset > out->size() || out->size() + mlen > raw_size) {
            *err = "match out of bounds";
            return false;
        }
        size_t from = out->size() - offset;
        for (size_t i = 0; i < mlen; i++)
            out->push_back((*out)[from + i]);
    }
    if (out->size() != raw_size) {
        *err = "block decompresses to " + std::to_string(out->size()) + " bytes, expected " +
               std::to_string(raw_size);
        return false;
    }
    return true;
}
