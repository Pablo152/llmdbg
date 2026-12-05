// Trading schedule: call phases, auctions and their randomised end times.
#pragma once

#include "events.h"
#include "prng.h"
#include "refdata.h"
#include "timer_queue.h"

#include <vector>

// What the schedule asks the engine to do.
class AuctionHooks {
public:
    virtual void begin_call(InstrId id, Phase phase) = 0;
    virtual void uncross(InstrId id, AuctionKind kind, Ts call_start, Price trigger_px) = 0;
    virtual void end_of_day() = 0;

protected:
    ~AuctionHooks() = default;
};

struct ScheduleConfig {
    Ts pre_open = hms(8, 0, 0);
    Ts open_a = hms(9, 0, 0);
    Ts open_b = hms(9, 15, 0);
    Ts closing_call = hms(17, 30, 0);
    Ts closing_uncross = hms(17, 35, 0);
    Ts end_of_day = hms(17, 40, 0);
    Ts random_end = 30 * kSecond;      // auctions end up to this much later
    Ts volatility_call = 2 * kMinute;  // minimum length of a volatility auction
};

class PhaseController {
public:
    PhaseController(const RefData& ref, TimerQueue& timers, MdBus& md, AuctionHooks& hooks,
                    const ScheduleConfig& cfg = ScheduleConfig());
    PhaseController(const PhaseController&) = delete;
    PhaseController& operator=(const PhaseController&) = delete;

    // Arms the day's schedule; call once before the replay.
    void start();

    Phase phase(InstrId id) const { return st_[size_t(id)].phase; }
    Ts call_started(InstrId id) const { return st_[size_t(id)].call_start; }
    const ScheduleConfig& config() const { return cfg_; }

    // Continuous trading hit a price outside the bands.
    void interrupt(InstrId id, Price trigger_px);
    size_t interruptions(InstrId id) const { return st_[size_t(id)].interruptions; }

private:
    struct State {
        Phase phase = Phase::Closed;
        Ts call_start = 0;
        Price trigger_px = kNoPrice;
        size_t interruptions = 0;
        TimerHandle end;
        Prng rng{1};
    };

    void set_phase(InstrId id, Phase p);
    void open_calls();
    void end_call(InstrId id, AuctionKind kind);
    void start_closing_call();
    Ts random_end(State& s);

    const RefData& ref_;
    TimerQueue& timers_;
    MdBus& md_;
    AuctionHooks& hooks_;
    ScheduleConfig cfg_;
    std::vector<State> st_;
};
