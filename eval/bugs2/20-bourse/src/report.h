// End-of-day bulletin.
#pragma once

#include "clearing.h"
#include "depth_feed.h"
#include "engine.h"
#include "gateway.h"
#include "msg.h"
#include "stats.h"
#include "surveillance.h"

#include <cstdio>
#include <string>

struct ReportInputs {
    const RefData* ref;
    const std::string* log_path;
    const LogStats* log;
    const TimerQueue* timers;
    const Engine* engine;
    const MarketStats* stats;
    const IndexCalculator* index;
    const Gateway* gateway;
    const ClearingFeed* clearing;
    const Surveillance* surveillance;
    const DepthFeed* depth;
};

// Prints the bulletin and runs the consistency checks; returns the number
// of failed checks.
int print_report(FILE* out, const ReportInputs& in);
