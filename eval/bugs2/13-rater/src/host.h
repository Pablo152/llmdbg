// The billing system's side of the rules language: the call and customer
// fields rule code can read, and the builtins it can call.
#pragma once

#include "../lib/bytecode.h"
#include "../lib/vm.h"
#include "calls.h"
#include "customers.h"
#include "numplan.h"

#include <map>
#include <set>
#include <string>
#include <vector>

enum BuiltinId {
    B_ZONE_OF,      // zone_of(number: string) -> string
    B_SAME_AREA,    // same_area(number: string) -> bool
    B_ONNET,        // onnet(number: string) -> bool
    B_FF,           // ff(number: string) -> bool
    B_HAS,          // has(option: string) -> bool
    B_WEEKDAY,      // weekday(t: time) -> int, 1 = Monday
    B_TIME_OF_DAY,  // time_of_day(t: time) -> duration
    B_HOLIDAY,      // public_holiday(t: time) -> bool
    B_ROAM_ZONE,    // roam_zone(country: string) -> string: "eu", "world" or ""
    B_BILL,         // bill(rate: money, d: duration, first: duration, step: duration) -> money
    B_PERCENT,      // percent(m: money, p: int) -> money
    B_MAX,          // max(a: money, b: money) -> money
    B_MIN,          // min(a: money, b: money) -> money
    B_MINUTES,      // minutes(d: duration) -> int, started minutes
    B_BUCKET,       // bucket(name: string)
    B_USED,         // used(allowance: string) -> duration, this month so far
    B_USE,          // use(allowance: string, d: duration)
    B__COUNT
};

enum FieldId {
    FLD_CALL_NUMBER,
    FLD_CALL_START,
    FLD_CALL_DURATION,
    FLD_CALL_ROAMING,
    FLD_CALL_VISITED,
    FLD_CUST_PLAN,
    FLD_CUST_ID,
    FLD__COUNT
};

class RatingHost : public trl::Host {
public:
    RatingHost(trl::StrPool &pool, NumberPlan &plan, const CustomerBook &book);

    static trl::HostSpec spec();

    void use_program(const trl::Program &p);
    void begin_call(const CallRecord &call, int customer);
    // Bucket the rules put the current call in ("other" if they did not).
    int bucket() const { return bucket_ >= 0 ? bucket_ : other_id_; }

    // Allowance used per customer and allowance name.
    const std::map<std::pair<int, std::string>, int64_t> &usage() const { return usage_; }

    int64_t field(int id) override;
    int64_t builtin(int id, const int64_t *args, int nargs) override;

private:
    const std::string &text(int64_t id) const { return pool_.str(static_cast<int>(id)); }
    [[noreturn]] void fail(const std::string &msg) const;

    trl::StrPool &pool_;
    NumberPlan &plan_;
    const CustomerBook &book_;
    std::set<int64_t> holidays_;
    int zone_ids_[Z__COUNT];
    int empty_id_;
    int eu_id_;
    int world_id_;
    int other_id_;

    const CallRecord *call_ = nullptr;
    const Customer *cust_ = nullptr;
    int cust_index_ = -1;
    std::map<std::pair<int, std::string>, int64_t> usage_;
    int number_id_ = -1;
    int visited_id_ = -1;
    int plan_id_ = -1;
    int cust_id_ = -1;
    int bucket_ = -1;
};
