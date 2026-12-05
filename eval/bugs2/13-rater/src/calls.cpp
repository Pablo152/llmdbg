#include "calls.h"
#include "crc32.h"
#include "customers.h"
#include "lz.h"
#include "numplan.h"
#include "util.h"

#include <cstring>

namespace {

constexpr int64_t kMaxDuration = 24 * 3600;
const char kMagic[8] = {'H', 'T', 'C', 'D', 'R', '1', 0, 0};

uint32_t get_u32(const uint8_t *p)
{
    return (static_cast<uint32_t>(p[0]) << 24) | (static_cast<uint32_t>(p[1]) << 16) |
           (static_cast<uint32_t>(p[2]) << 8) | p[3];
}

// A cursor over BER-encoded bytes.
class Ber {
public:
    Ber(const uint8_t *p, size_t len) : p_(p), end_(p + len) {}
    bool done() const { return p_ >= end_; }

    // Reads one TLV; |*val| points at the contents.
    bool next(uint8_t *tag, const uint8_t **val, size_t *len)
    {
        if (end_ - p_ < 2)
            return false;
        *tag = *p_++;
        size_t l = *p_++;
        if (l & 0x80) {
            size_t n = l & 0x7f;
            if (n == 0 || n > 4 || static_cast<size_t>(end_ - p_) < n)
                return false;
            l = 0;
            for (size_t i = 0; i < n; i++)
                l = (l << 8) | *p_++;
        }
        if (static_cast<size_t>(end_ - p_) < l)
            return false;
        *val = p_;
        *len = l;
        p_ += l;
        return true;
    }

private:
    const uint8_t *p_;
    const uint8_t *end_;
};

bool ber_integer(const uint8_t *v, size_t len, int64_t *out)
{
    if (len == 0 || len > 8)
        return false;
    int64_t x = (v[0] & 0x80) ? -1 : 0;
    for (size_t i = 0; i < len; i++)
        x = static_cast<int64_t>((static_cast<uint64_t>(x) << 8) | v[i]);
    *out = x;
    return true;
}

bool address_string(const uint8_t *v, size_t len, std::string *out)
{
    if (len < 2 || v[0] != 0x91)
        return false;
    std::string s = "+";
    for (size_t i = 1; i < len; i++) {
        unsigned lo = v[i] & 0x0f, hi = v[i] >> 4;
        if (lo > 9)
            return false;
        s += static_cast<char>('0' + lo);
        if (hi == 0x0f) {
            if (i + 1 != len)
                return false;
            break;
        }
        if (hi > 9)
            return false;
        s += static_cast<char>('0' + hi);
    }
    *out = s;
    return true;
}

class BlockDecoder {
public:
    BlockDecoder(const NumberPlan &plan, const CustomerBook &book, std::vector<CallRecord> *out)
        : plan_(plan), book_(book), out_(out) {}
    bool decode(const std::vector<uint8_t> &raw, int block, std::string *err);

private:
    bool record(const uint8_t *v, size_t len, std::string *err);

    const NumberPlan &plan_;
    const CustomerBook &book_;
    std::vector<CallRecord> *out_;
    int block_ = 0;
    long long seq_ = 0;
    Timestamp time_ = 0;
};

bool BlockDecoder::decode(const std::vector<uint8_t> &raw, int block, std::string *err)
{
    Ber outer(raw.data(), raw.size());
    uint8_t tag;
    const uint8_t *v;
    size_t len;
    if (!outer.next(&tag, &v, &len) || tag != 0x61 || !outer.done()) {
        *err = "not a CDR block";
        return false;
    }
    Ber in(v, len);
    int64_t number = -1, base = -1, first = -1;
    bool have_records = false;
    block_ = block;
    while (!in.done()) {
        if (!in.next(&tag, &v, &len)) {
            *err = "bad block header";
            return false;
        }
        int64_t x;
        switch (tag) {
        case 0x80:
        case 0x81:
        case 0x82:
            if (!ber_integer(v, len, &x)) {
                *err = "bad integer in block header";
                return false;
            }
            (tag == 0x80 ? number : tag == 0x81 ? base : first) = x;
            break;
        case 0xA3: {
            if (number != block || base < 0 || first <= 0) {
                *err = "block header incomplete or out of order";
                return false;
            }
            have_records = true;
            seq_ = first;
            time_ = base;
            Ber recs(v, len);
            while (!recs.done()) {
                if (!recs.next(&tag, &v, &len) || tag != 0x30) {
                    *err = "bad record";
                    return false;
                }
                if (!record(v, len, err))
                    return false;
            }
            break;
        }
        default:
            break;   // fields added by later versions
        }
    }
    if (!have_records) {
        *err = "block without records";
        return false;
    }
    return true;
}

bool BlockDecoder::record(const uint8_t *v, size_t len, std::string *err)
{
    std::string where = "record " + std::to_string(seq_) + ": ";
    Ber r(v, len);
    CallRecord c;
    c.seq = seq_++;
    c.block = block_;
    c.duration = -1;
    c.start = -1;
    uint8_t tag;
    size_t l;
    while (!r.done()) {
        if (!r.next(&tag, &v, &l)) {
            *err = where + "bad field";
            return false;
        }
        int64_t x;
        switch (tag) {
        case 0x80:
            if (!address_string(v, l, &c.calling)) {
                *err = where + "bad calling number";
                return false;
            }
            break;
        case 0x81:
            if (!ber_integer(v, l, &x) || x < 0) {
                *err = where + "bad start time";
                return false;
            }
            time_ += x;
            c.start = time_;
            break;
        case 0x82:
            if (!ber_integer(v, l, &x) || x < 0 || x > kMaxDuration) {
                *err = where + "bad duration";
                return false;
            }
            c.duration = x;
            break;
        case 0x83:
            if (!address_string(v, l, &c.number)) {
                *err = where + "bad called number";
                return false;
            }
            break;
        case 0x84:
            c.visited.assign(reinterpret_cast<const char *>(v), l);
            break;
        default:
            break;
        }
    }
    if (c.calling.empty() || c.number.empty() || c.start < 0 || c.duration < 0) {
        *err = where + "missing field";
        return false;
    }
    if (c.visited == "DE")
        c.visited.clear();
    if (!c.visited.empty() && !plan_.country(c.visited)) {
        *err = where + "unknown country '" + c.visited + "'";
        return false;
    }
    int cust = book_.find_by_number(c.calling);
    if (cust >= 0)
        c.customer = book_.at(cust).id;
    out_->push_back(std::move(c));
    return true;
}

} // namespace

bool load_calls(const std::string &path, const NumberPlan &plan, const CustomerBook &book,
                std::vector<CallRecord> *out, std::string *err)
{
    std::string text;
    if (!read_file(path, &text)) {
        *err = path + ": cannot read file";
        return false;
    }
    const uint8_t *p = reinterpret_cast<const uint8_t *>(text.data());
    size_t size = text.size();
    if (size < 16 || std::memcmp(p, kMagic, sizeof kMagic) != 0) {
        *err = path + ": not an HTCDR version 1 file";
        return false;
    }
    uint32_t nblocks = get_u32(p + 8), nrecords = get_u32(p + 12);
    size_t pos = 16;
    out->clear();
    out->reserve(nrecords);
    BlockDecoder dec(plan, book, out);
    std::vector<uint8_t> raw;
    for (uint32_t b = 0; b < nblocks; b++) {
        std::string where = path + ": block " + std::to_string(b) + ": ";
        if (size - pos < 12) {
            *err = where + "truncated";
            return false;
        }
        uint32_t stored = get_u32(p + pos), raw_size = get_u32(p + pos + 4);
        uint32_t crc = get_u32(p + pos + 8);
        pos += 12;
        if (size - pos < stored) {
            *err = where + "truncated";
            return false;
        }
        if (!lz_decompress(p + pos, stored, raw_size, &raw, err)) {
            *err = where + *err;
            return false;
        }
        if (crc32(raw.data(), raw.size()) != crc) {
            *err = where + "CRC mismatch";
            return false;
        }
        pos += stored;
        if (!dec.decode(raw, static_cast<int>(b), err)) {
            *err = where + *err;
            return false;
        }
    }
    if (pos != size || out->size() != nrecords) {
        *err = path + ": " + std::to_string(out->size()) + " records decoded, header says " +
               std::to_string(nrecords) + (pos != size ? ", trailing bytes" : "");
        return false;
    }
    return true;
}
