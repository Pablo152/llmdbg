// Reference data: instruments, members and gateway sessions.
#pragma once

#include "clock.h"
#include "fixed.h"

#include <cstdint>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

using InstrId = int32_t;
using MemberId = uint32_t;
using SessionId = uint32_t;

struct Instrument {
    InstrId id = 0;
    std::string symbol;
    std::string isin;
    char group = 'A';
    int liquidity_band = 1;
    Qty lot = 1;
    Price ref_price = 0;     // previous close
    int dynamic_band_bp = 0; // allowed move from the last price
    int static_band_bp = 0;  // allowed move from the last auction price
    Qty max_order_qty = 0;
};

struct Member {
    MemberId id = 0;
    std::string code;
    std::string name;
    Amount max_order_value = 0;
    Amount credit_limit = 0;
};

struct SessionConfig {
    SessionId id = 0;
    std::string name;
    MemberId member = 0;
    bool cancel_on_disconnect = false;
    Ts heartbeat_interval = 0;
    int max_msgs_per_sec = 0;
};

class RefData {
public:
    // Loads instruments.csv, members.csv and sessions.csv from dir.
    bool load(const std::string& dir, std::string* err);

    const std::vector<Instrument>& instruments() const { return instruments_; }
    const std::vector<Member>& members() const { return members_; }
    const std::vector<SessionConfig>& sessions() const { return sessions_; }

    const Instrument& instrument(InstrId id) const { return instruments_[size_t(id)]; }
    const Member& member(MemberId id) const { return members_[id]; }
    const SessionConfig& session(SessionId id) const { return sessions_[id]; }

    // -1 / UINT32_MAX when unknown
    InstrId find_symbol(std::string_view sym) const;
    MemberId find_member(std::string_view code) const;
    SessionId find_session(std::string_view name) const;

    static constexpr uint32_t kNone = UINT32_MAX;

private:
    bool load_instruments(const std::string& path, std::string* err);
    bool load_members(const std::string& path, std::string* err);
    bool load_sessions(const std::string& path, std::string* err);

    std::vector<Instrument> instruments_;
    std::vector<Member> members_;
    std::vector<SessionConfig> sessions_;
    std::unordered_map<std::string, InstrId> by_symbol_;
    std::unordered_map<std::string, MemberId> by_code_;
    std::unordered_map<std::string, SessionId> by_session_;
};

// Splits one CSV line on commas (no quoting in the reference files).
std::vector<std::string_view> split_csv(std::string_view line);
