#include "msg.h"

#include "crc32.h"

#include <cstdio>
#include <cstring>
#include <fstream>
#include <iterator>

const char* msg_type_name(MsgType t)
{
    switch (t) {
    case MsgType::Logon: return "LOGON";
    case MsgType::Logout: return "LOGOUT";
    case MsgType::Heartbeat: return "HB";
    case MsgType::New: return "NEW";
    case MsgType::Amend: return "AMEND";
    case MsgType::Cancel: return "CANCEL";
    case MsgType::MassCancel: return "MASS";
    case MsgType::Drop: return "DROP";
    }
    return "?";
}

namespace {

class Reader {
public:
    Reader(const unsigned char* p, size_t n) : p_(p), end_(p + n) {}

    bool uvar(uint64_t* out)
    {
        uint64_t v = 0;
        for (int shift = 0; shift < 64; shift += 7) {
            if (p_ == end_)
                return false;
            unsigned char b = *p_++;
            v |= uint64_t(b & 0x7f) << shift;
            if ((b & 0x80) == 0) {
                *out = v;
                return true;
            }
        }
        return false;
    }
    bool svar(int64_t* out)
    {
        uint64_t u;
        if (!uvar(&u))
            return false;
        *out = (u & 1) ? -int64_t(u >> 1) - 1 : int64_t(u >> 1);
        return true;
    }
    bool byte(unsigned* out)
    {
        if (p_ == end_)
            return false;
        *out = *p_++;
        return true;
    }
    bool skip(size_t n)
    {
        if (n > size_t(end_ - p_))
            return false;
        p_ += n;
        return true;
    }
    bool done() const { return p_ == end_; }
    const unsigned char* pos() const { return p_; }

private:
    const unsigned char* p_;
    const unsigned char* end_;
};

const MsgType kTypes[] = {MsgType::Logon, MsgType::Logout,     MsgType::Heartbeat, MsgType::New,
                          MsgType::Amend, MsgType::Cancel,     MsgType::MassCancel, MsgType::Drop};
const OrdType kOrdTypes[] = {OrdType::Limit, OrdType::Market, OrdType::Stop, OrdType::StopLimit};
const Tif kTifs[] = {Tif::Day, Tif::Gtc, Tif::Gtt, Tif::Ioc, Tif::Fok};
const char kCapacities[] = {'A', 'P', 'M'};

} // namespace

// Decodes the message part of one record (after the timestamp).
bool OrderLog::decode(const unsigned char* p, size_t n, Ts ts, Msg* m, std::string* why)
{
    Reader r(p, n);
    uint64_t session, type;
    m->ts = ts;
    if (!r.uvar(&session) || session >= ref_.sessions().size()) {
        *why = "bad session";
        return false;
    }
    if (!r.uvar(&type) || type >= sizeof kTypes / sizeof kTypes[0]) {
        *why = "bad message type";
        return false;
    }
    m->session = SessionId(session);
    m->type = kTypes[type];
    SessionState& st = sess_[session];
    if (m->type != MsgType::Drop) {
        int64_t d;
        if (!r.svar(&d)) {
            *why = "bad sequence number";
            return false;
        }
        if (m->type == MsgType::Logon)
            st.seq = 0;
        int64_t seq = int64_t(st.seq) + 1 + d;
        if (seq <= 0) {
            *why = "bad sequence number";
            return false;
        }
        m->seq = uint64_t(seq);
        st.seq = m->seq;
    }
    if (m->type == MsgType::New || m->type == MsgType::Amend || m->type == MsgType::Cancel) {
        int64_t d;
        if (!r.svar(&d) || int64_t(st.clid) + d <= 0) {
            *why = "bad client order id";
            return false;
        }
        st.clid = uint64_t(int64_t(st.clid) + d);
        m->clid = st.clid;
    }
    uint64_t v;
    int64_t d;
    switch (m->type) {
    case MsgType::New: {
        unsigned flags, flags2;
        if (!r.uvar(&v) || v >= ref_.instruments().size()) {
            *why = "bad instrument";
            return false;
        }
        m->instr = InstrId(v);
        if (!r.byte(&flags) || !r.byte(&flags2) || ((flags >> 3) & 7) > 4 || (flags >> 6) > 2 || flags2 > 7) {
            *why = "bad order flags";
            return false;
        }
        m->side = (flags & 1) ? Side::Sell : Side::Buy;
        m->ord_type = kOrdTypes[(flags >> 1) & 3];
        m->tif = kTifs[(flags >> 3) & 7];
        m->capacity = kCapacities[flags >> 6];
        if (!r.uvar(&v) || v == 0 || v > 1000000000) {
            *why = "bad quantity";
            return false;
        }
        m->qty = Qty(v);
        Price last = st.px;
        if (flags2 & 2) {
            if (!r.svar(&d) || last + d <= 0) {
                *why = "bad price";
                return false;
            }
            m->px = last = last + d;
        }
        if (flags2 & 4) {
            if (!r.svar(&d) || last + d <= 0) {
                *why = "bad stop price";
                return false;
            }
            m->stop_px = last = last + d;
        }
        st.px = last;
        if (m->tif == Tif::Gtt) {
            if (!r.uvar(&v) || v > 86400) {
                *why = "bad expiry";
                return false;
            }
            m->expire = (ts / kSecond + Ts(v)) * kSecond;
        }
        if (flags2 & 1) {
            if (!r.uvar(&v) || v == 0 || v > 1000000000) {
                *why = "bad peak";
                return false;
            }
            m->peak = Qty(v);
        }
        bool limit = m->ord_type == OrdType::Limit || m->ord_type == OrdType::StopLimit;
        bool stop = m->ord_type == OrdType::Stop || m->ord_type == OrdType::StopLimit;
        if (limit != ((flags2 & 2) != 0) || stop != ((flags2 & 4) != 0)) {
            *why = "prices do not match the order type";
            return false;
        }
        break;
    }
    case MsgType::Amend:
        if (!r.uvar(&v) || v == 0 || v > 1000000000 || !r.svar(&d) || st.px + d <= 0) {
            *why = "bad amendment";
            return false;
        }
        m->qty = Qty(v);
        m->px = st.px = st.px + d;
        break;
    case MsgType::MassCancel:
        if (!r.uvar(&v) || v > ref_.instruments().size()) {
            *why = "bad instrument";
            return false;
        }
        m->instr = InstrId(v) - 1;
        break;
    default:
        break;
    }
    if (!r.done()) {
        *why = "trailing bytes";
        return false;
    }
    return true;
}

bool OrderLog::load(const std::string& path, std::string* err)
{
    std::ifstream in(path, std::ios::binary);
    if (!in) {
        *err = path + ": cannot open";
        return false;
    }
    std::string data((std::istreambuf_iterator<char>(in)), std::istreambuf_iterator<char>());
    const unsigned char* base = reinterpret_cast<const unsigned char*>(data.data());
    stats_.bytes = data.size();
    if (data.size() < 12 || std::memcmp(base, "BRSCAP1\n", 8) != 0) {
        *err = path + ": not a gateway capture";
        return false;
    }
    const size_t body_end = data.size() - 4;
    uint32_t stored = uint32_t(base[body_end]) | uint32_t(base[body_end + 1]) << 8 |
                      uint32_t(base[body_end + 2]) << 16 | uint32_t(base[body_end + 3]) << 24;
    stats_.crc = crc32_update(0, base, body_end);
    if (stats_.crc != stored) {
        *err = path + ": CRC mismatch (truncated or damaged capture?)";
        return false;
    }
    stats_.trailer_ok = true;

    Reader file(base + 8, body_end - 8);
    uint64_t count;
    if (!file.uvar(&count)) {
        *err = path + ": bad header";
        return false;
    }
    sess_.assign(ref_.sessions().size(), SessionState());
    Ts ts = 0;
    for (uint64_t i = 0; i < count; i++) {
        uint64_t len;
        const unsigned char* rec = file.pos();
        if (!file.uvar(&len) || len > size_t(base + body_end - file.pos())) {
            *err = path + ": broken framing at record " + std::to_string(i + 1);
            return false;
        }
        const unsigned char* body = file.pos();
        uint64_t dt;
        Reader head(body, len);
        stats_.records++;
        Msg m;
        std::string why;
        m.line = uint32_t(i + 1);
        if (!head.uvar(&dt)) {
            why = "bad timestamp";
        } else {
            ts += Ts(dt);
            size_t used = size_t(head.pos() - body);
            if (ts >= 24 * kHour)
                why = "timestamp past midnight";
            else if (decode(head.pos(), len - used, ts, &m, &why))
                msgs_.push_back(m);
        }
        if (!why.empty()) {
            stats_.malformed++;
            std::fprintf(stderr, "%s: record %llu (offset %zu): %s\n", path.c_str(), (unsigned long long)(i + 1),
                         size_t(rec - base), why.c_str());
        }
        file.skip(size_t(len));
    }
    if (!file.done()) {
        *err = path + ": data after the last record";
        return false;
    }
    return true;
}
