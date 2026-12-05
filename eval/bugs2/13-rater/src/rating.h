// Runs the tariff's rate() function once for every call of the period.
#pragma once

#include "../lib/bytecode.h"
#include "calls.h"
#include "customers.h"
#include "host.h"
#include "money.h"

#include <map>
#include <string>
#include <vector>

struct RatedCall {
    size_t call;        // index into the call list
    int customer;       // index into the customer book
    Money charge;       // whole cents
    int bucket;         // string id
};

struct RatingRun {
    std::vector<RatedCall> rated;
    size_t outside = 0;      // calls that started outside the period
    size_t rejected = 0;     // unknown customer or rule error
    std::vector<std::string> problems;
    uint64_t instructions = 0;
    std::map<std::pair<int, std::string>, int64_t> usage;   // allowances used
};

// Rates the calls that start in [from, until).
RatingRun rate_calls(const trl::Program &prog, RatingHost &host, const CustomerBook &book,
                     const std::vector<CallRecord> &calls, Timestamp from, Timestamp until);
