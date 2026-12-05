#include "host.h"

#include <algorithm>

using trl::Type;

RatingHost::RatingHost(trl::StrPool &pool, NumberPlan &plan, const CustomerBook &book)
    : pool_(pool), plan_(plan), book_(book)
{
    for (int z = 0; z < Z__COUNT; z++)
        zone_ids_[z] = pool_.intern(zone_name(z));
    empty_id_ = pool_.intern("");
    eu_id_ = pool_.intern("eu");
    world_id_ = pool_.intern("world");
    other_id_ = pool_.intern("other");
}

trl::HostSpec RatingHost::spec()
{
    trl::HostSpec s;
    s.builtins.resize(B__COUNT);
    s.builtins[B_ZONE_OF] = {"zone_of", Type::String, {Type::String}};
    s.builtins[B_SAME_AREA] = {"same_area", Type::Bool, {Type::String}};
    s.builtins[B_ONNET] = {"onnet", Type::Bool, {Type::String}};
    s.builtins[B_FF] = {"ff", Type::Bool, {Type::String}};
    s.builtins[B_HAS] = {"has", Type::Bool, {Type::String}};
    s.builtins[B_WEEKDAY] = {"weekday", Type::Int, {Type::Time}};
    s.builtins[B_TIME_OF_DAY] = {"time_of_day", Type::Duration, {Type::Time}};
    s.builtins[B_HOLIDAY] = {"public_holiday", Type::Bool, {Type::Time}};
    s.builtins[B_ROAM_ZONE] = {"roam_zone", Type::String, {Type::String}};
    s.builtins[B_BILL] = {"bill", Type::Money,
                          {Type::Money, Type::Duration, Type::Duration, Type::Duration}};
    s.builtins[B_PERCENT] = {"percent", Type::Money, {Type::Money, Type::Int}};
    s.builtins[B_MAX] = {"max", Type::Money, {Type::Money, Type::Money}};
    s.builtins[B_MIN] = {"min", Type::Money, {Type::Money, Type::Money}};
    s.builtins[B_MINUTES] = {"minutes", Type::Int, {Type::Duration}};
    s.builtins[B_BUCKET] = {"bucket", Type::Void, {Type::String}};
    s.builtins[B_USED] = {"used", Type::Duration, {Type::String}};
    s.builtins[B_USE] = {"use", Type::Void, {Type::String, Type::Duration}};

    s.fields.resize(FLD__COUNT);
    s.fields[FLD_CALL_NUMBER] = {"call.number", Type::String};
    s.fields[FLD_CALL_START] = {"call.start", Type::Time};
    s.fields[FLD_CALL_DURATION] = {"call.duration", Type::Duration};
    s.fields[FLD_CALL_ROAMING] = {"call.roaming", Type::Bool};
    s.fields[FLD_CALL_VISITED] = {"call.visited", Type::String};
    s.fields[FLD_CUST_PLAN] = {"cust.plan", Type::String};
    s.fields[FLD_CUST_ID] = {"cust.id", Type::String};
    return s;
}

void RatingHost::use_program(const trl::Program &p)
{
    holidays_.clear();
    for (const trl::Holiday &h : p.holidays)
        holidays_.insert(h.day);
}

void RatingHost::begin_call(const CallRecord &call, int customer)
{
    call_ = &call;
    cust_ = &book_.at(customer);
    cust_index_ = customer;
    number_id_ = pool_.intern(call.number);
    visited_id_ = pool_.intern(call.visited);
    plan_id_ = pool_.intern(cust_->plan);
    cust_id_ = pool_.intern(cust_->id);
    bucket_ = -1;
}

void RatingHost::fail(const std::string &msg) const
{
    throw trl::RuntimeError("<builtin>", 0, msg);
}

int64_t RatingHost::field(int id)
{
    switch (id) {
    case FLD_CALL_NUMBER: return number_id_;
    case FLD_CALL_START: return call_->start;
    case FLD_CALL_DURATION: return call_->duration;
    case FLD_CALL_ROAMING: return call_->visited.empty() ? 0 : 1;
    case FLD_CALL_VISITED: return visited_id_;
    case FLD_CUST_PLAN: return plan_id_;
    case FLD_CUST_ID: return cust_id_;
    default: fail("unknown field " + std::to_string(id));
    }
}

int64_t RatingHost::builtin(int id, const int64_t *args, int nargs)
{
    (void)nargs;   // checked by the compiler against spec()
    switch (id) {
    case B_ZONE_OF: {
        const PrefixEntry *e = plan_.lookup(text(args[0]));
        return zone_ids_[e ? e->zone : static_cast<uint8_t>(Z_UNKNOWN)];
    }
    case B_SAME_AREA: {
        const PrefixEntry *callee = plan_.lookup(text(args[0]));
        const PrefixEntry *own = plan_.lookup(cust_->number);
        return callee && own && callee == own && callee->zone == Z_NATIONAL && callee->ndc_len > 0;
    }
    case B_ONNET:
        return book_.is_subscriber(text(args[0]));
    case B_FF: {
        const std::string &n = text(args[0]);
        return std::find(cust_->ff.begin(), cust_->ff.end(), n) != cust_->ff.end();
    }
    case B_HAS: {
        const std::string &o = text(args[0]);
        return std::find(cust_->options.begin(), cust_->options.end(), o) != cust_->options.end();
    }
    case B_WEEKDAY:
        return iso_weekday(args[0]);
    case B_TIME_OF_DAY:
        return second_of_day(args[0]);
    case B_HOLIDAY:
        return holidays_.count(day_number(args[0])) != 0;
    case B_ROAM_ZONE: {
        if (args[0] == empty_id_)
            return empty_id_;
        const CountryEntry *c = plan_.country(text(args[0]));
        return c && c->eea ? eu_id_ : world_id_;
    }
    case B_BILL: {
        int64_t rate = args[0], dur = args[1], first = args[2], step = args[3];
        if (step <= 0 || first < 0 || rate < 0)
            fail("bill: bad billing interval or rate");
        if (dur <= 0)
            return 0;
        int64_t billed = first;
        if (dur > first)
            billed = first + (dur - first + step - 1) / step * step;
        return (rate * billed + 30) / 60;
    }
    case B_PERCENT: {
        int64_t m = args[0], p = args[1];
        int64_t v = m * p;
        return v >= 0 ? (v + 50) / 100 : -((-v + 50) / 100);
    }
    case B_MAX:
        return std::max(args[0], args[1]);
    case B_MIN:
        return std::min(args[0], args[1]);
    case B_MINUTES:
        return args[0] <= 0 ? 0 : (args[0] + 59) / 60;
    case B_BUCKET:
        bucket_ = static_cast<int>(args[0]);
        return 0;
    case B_USED: {
        auto it = usage_.find({cust_index_, text(args[0])});
        return it == usage_.end() ? 0 : it->second;
    }
    case B_USE:
        if (args[1] < 0)
            fail("use: negative amount");
        usage_[{cust_index_, text(args[0])}] += args[1];
        return 0;
    default:
        fail("unknown builtin " + std::to_string(id));
    }
}
