// The gateway capture: every inbound order-entry message of one trading
// day, in arrival order.
//
// The file starts with "BRSCAP1\n" and the number of records (varint) and
// ends with the CRC-32 of everything before it (4 bytes, little-endian).
// Each record is a varint length followed by the message. Integers are
// LEB128 varints (signed ones zigzag-coded). Timestamps are deltas from the
// previous record; sequence numbers, client order ids and prices are deltas
// from the same session's previous message, as the gateway sends them:
//
//   ts delta, session index, type, [seq delta (not for DROP)]
//   NEW     clid delta, instrument index, flags (side | type << 1 | tif << 3 |
//           capacity << 6), flags2 (1 peak, 2 price, 4 stop), qty,
//           [price delta], [stop delta], [GTT expiry: seconds after ts], [peak]
//   AMEND   clid delta, qty, price delta
//   CANCEL  clid delta
//   MASS    instrument index + 1, 0 for all instruments
//
// DROP is a connection loss seen by the network layer.
#pragma once

#include "clock.h"
#include "fixed.h"
#include "refdata.h"
#include "types.h"

#include <string>
#include <vector>

enum class MsgType : uint8_t { Logon, Logout, Heartbeat, New, Amend, Cancel, MassCancel, Drop };

const char* msg_type_name(MsgType t);

struct Msg {
    Ts ts = 0;
    SessionId session = 0;
    uint64_t seq = 0;
    MsgType type = MsgType::Heartbeat;
    // NEW / AMEND / CANCEL
    uint64_t clid = 0;
    InstrId instr = -1;  // NEW, optional for MASS
    Side side = Side::Buy;
    OrdType ord_type = OrdType::Limit;
    Tif tif = Tif::Day;
    Qty qty = 0;
    Price px = kNoPrice;
    Price stop_px = kNoPrice;
    Ts expire = 0;
    Qty peak = 0;
    char capacity = 'A';
    uint32_t line = 0;
};

struct LogStats {
    size_t bytes = 0;
    size_t records = 0;
    size_t malformed = 0;
    bool trailer_ok = false;
    uint32_t crc = 0;
};

class OrderLog {
public:
    explicit OrderLog(const RefData& ref) : ref_(ref) {}
    // Reads and decodes the whole capture; returns false if it cannot be
    // read, its framing is broken or its CRC does not match. Records that
    // do not decode are reported on stderr and skipped.
    bool load(const std::string& path, std::string* err);

    const std::vector<Msg>& messages() const { return msgs_; }
    const LogStats& stats() const { return stats_; }

private:
    struct SessionState {
        uint64_t seq = 0;
        uint64_t clid = 0;
        Price px = 0;
    };
    bool decode(const unsigned char* p, size_t n, Ts ts, Msg* m, std::string* why);

    std::vector<SessionState> sess_;

    const RefData& ref_;
    std::vector<Msg> msgs_;
    LogStats stats_;
};
