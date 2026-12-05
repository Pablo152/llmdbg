#include "refdata.h"

#include "ticks.h"

#include <cstdio>
#include <fstream>
#include <sstream>

std::vector<std::string_view> split_csv(std::string_view line)
{
    std::vector<std::string_view> out;
    size_t start = 0;
    for (;;) {
        size_t comma = line.find(',', start);
        std::string_view f = line.substr(start, comma == std::string_view::npos ? std::string_view::npos : comma - start);
        while (!f.empty() && (f.front() == ' ' || f.front() == '\t'))
            f.remove_prefix(1);
        while (!f.empty() && (f.back() == ' ' || f.back() == '\t' || f.back() == '\r'))
            f.remove_suffix(1);
        out.push_back(f);
        if (comma == std::string_view::npos)
            break;
        start = comma + 1;
    }
    return out;
}

namespace {

// Reads the data lines of a reference file (skips blanks and '#' comments).
bool read_rows(const std::string& path, size_t fields, std::vector<std::vector<std::string>>* rows,
               std::string* err)
{
    std::ifstream in(path);
    if (!in) {
        *err = path + ": cannot open";
        return false;
    }
    std::string line;
    int lineno = 0;
    while (std::getline(in, line)) {
        lineno++;
        if (line.empty() || line[0] == '#' || line == "\r")
            continue;
        auto f = split_csv(line);
        if (f.size() != fields) {
            *err = path + ":" + std::to_string(lineno) + ": expected " + std::to_string(fields) + " fields, got " +
                   std::to_string(f.size());
            return false;
        }
        std::vector<std::string> row;
        for (auto v : f)
            row.emplace_back(v);
        rows->push_back(std::move(row));
    }
    return true;
}

bool to_int(const std::string& s, long long lo, long long hi, long long* out)
{
    uint64_t v;
    if (!parse_uint(s.data(), s.size(), &v) || (long long)v < lo || (long long)v > hi)
        return false;
    *out = (long long)v;
    return true;
}

// Percentages with up to two decimals, as basis points.
bool to_bp(const std::string& s, int* out)
{
    Price p;
    if (!parse_price(s.data(), s.size(), &p) || p % 100 != 0 || p > 100 * kPriceScale)
        return false;
    *out = int(p / 100);
    return true;
}

std::string where(const std::string& path, size_t row)
{
    return path + ": record " + std::to_string(row + 1) + ": ";
}

} // namespace

bool RefData::load_instruments(const std::string& path, std::string* err)
{
    std::vector<std::vector<std::string>> rows;
    if (!read_rows(path, 9, &rows, err))
        return false;
    for (size_t i = 0; i < rows.size(); i++) {
        const auto& r = rows[i];
        Instrument in;
        long long band, lot, maxq;
        in.id = InstrId(instruments_.size());
        in.symbol = r[0];
        in.isin = r[1];
        if (r[2].size() != 1 || (r[2][0] != 'A' && r[2][0] != 'B')) {
            *err = where(path, i) + "group must be A or B";
            return false;
        }
        in.group = r[2][0];
        if (!to_int(r[3], 1, kLiquidityBands, &band) || !to_int(r[4], 1, 1000000, &lot) ||
            !to_int(r[8], 1, 100000000, &maxq)) {
            *err = where(path, i) + "bad band, lot or max quantity";
            return false;
        }
        in.liquidity_band = int(band);
        in.lot = lot;
        in.max_order_qty = maxq;
        if (!parse_price(r[5].data(), r[5].size(), &in.ref_price) || !on_tick(in.ref_price, in.liquidity_band)) {
            *err = where(path, i) + "bad reference price " + r[5];
            return false;
        }
        if (!to_bp(r[6], &in.dynamic_band_bp) || !to_bp(r[7], &in.static_band_bp)) {
            *err = where(path, i) + "bad price band";
            return false;
        }
        if (!by_symbol_.emplace(in.symbol, in.id).second) {
            *err = where(path, i) + "duplicate symbol " + in.symbol;
            return false;
        }
        instruments_.push_back(std::move(in));
    }
    return true;
}

bool RefData::load_members(const std::string& path, std::string* err)
{
    std::vector<std::vector<std::string>> rows;
    if (!read_rows(path, 4, &rows, err))
        return false;
    for (size_t i = 0; i < rows.size(); i++) {
        const auto& r = rows[i];
        Member m;
        long long maxv, credit;
        m.id = MemberId(members_.size());
        m.code = r[0];
        m.name = r[1];
        if (!to_int(r[2], 1, 1000000000000LL, &maxv) || !to_int(r[3], 1, 1000000000000LL, &credit)) {
            *err = where(path, i) + "bad limits";
            return false;
        }
        m.max_order_value = maxv * kPriceScale;
        m.credit_limit = credit * kPriceScale;
        if (!by_code_.emplace(m.code, m.id).second) {
            *err = where(path, i) + "duplicate member " + m.code;
            return false;
        }
        members_.push_back(std::move(m));
    }
    return true;
}

bool RefData::load_sessions(const std::string& path, std::string* err)
{
    std::vector<std::vector<std::string>> rows;
    if (!read_rows(path, 5, &rows, err))
        return false;
    for (size_t i = 0; i < rows.size(); i++) {
        const auto& r = rows[i];
        SessionConfig s;
        long long hb, rate;
        s.id = SessionId(sessions_.size());
        s.name = r[0];
        s.member = find_member(r[1]);
        if (s.member == kNone) {
            *err = where(path, i) + "unknown member " + r[1];
            return false;
        }
        if (r[2] != "Y" && r[2] != "N") {
            *err = where(path, i) + "cancel-on-disconnect must be Y or N";
            return false;
        }
        s.cancel_on_disconnect = r[2] == "Y";
        if (!to_int(r[3], 1, 300, &hb) || !to_int(r[4], 1, 10000, &rate)) {
            *err = where(path, i) + "bad heartbeat interval or rate";
            return false;
        }
        s.heartbeat_interval = hb * kSecond;
        s.max_msgs_per_sec = int(rate);
        if (!by_session_.emplace(s.name, s.id).second) {
            *err = where(path, i) + "duplicate session " + s.name;
            return false;
        }
        sessions_.push_back(std::move(s));
    }
    return true;
}

bool RefData::load(const std::string& dir, std::string* err)
{
    return load_instruments(dir + "/instruments.csv", err) && load_members(dir + "/members.csv", err) &&
           load_sessions(dir + "/sessions.csv", err);
}

InstrId RefData::find_symbol(std::string_view sym) const
{
    auto it = by_symbol_.find(std::string(sym));
    return it == by_symbol_.end() ? -1 : it->second;
}

MemberId RefData::find_member(std::string_view code) const
{
    auto it = by_code_.find(std::string(code));
    return it == by_code_.end() ? kNone : it->second;
}

SessionId RefData::find_session(std::string_view name) const
{
    auto it = by_session_.find(std::string(name));
    return it == by_session_.end() ? kNone : it->second;
}
