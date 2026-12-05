#include "phases.h"

PhaseController::PhaseController(const RefData& ref, TimerQueue& timers, MdBus& md, AuctionHooks& hooks,
                                 const ScheduleConfig& cfg)
    : ref_(ref), timers_(timers), md_(md), hooks_(hooks), cfg_(cfg), st_(ref.instruments().size())
{
    for (const Instrument& in : ref_.instruments())
        st_[size_t(in.id)].rng = Prng(Prng::seed_from(in.symbol, 0x5eed));
}

Ts PhaseController::random_end(State& s)
{
    return Ts(s.rng.below(uint64_t(cfg_.random_end / kMilli))) * kMilli;
}

void PhaseController::start()
{
    timers_.post(cfg_.pre_open, [this] { open_calls(); });
    for (const Instrument& in : ref_.instruments()) {
        State& s = st_[size_t(in.id)];
        Ts open = (in.group == 'A' ? cfg_.open_a : cfg_.open_b) + random_end(s);
        InstrId id = in.id;
        s.end = timers_.at(open, [this, id] { end_call(id, AuctionKind::Opening); });
    }
    timers_.post(cfg_.closing_call, [this] { start_closing_call(); });
    timers_.post(cfg_.end_of_day, [this] {
        for (State& s : st_) {
            s.end.reset();
        }
        hooks_.end_of_day();
        for (const Instrument& in : ref_.instruments())
            set_phase(in.id, Phase::Closed);
    });
}

void PhaseController::set_phase(InstrId id, Phase p)
{
    State& s = st_[size_t(id)];
    if (s.phase == p)
        return;
    PhaseEvent e;
    e.instr = id;
    e.ts = timers_.now();
    e.from = s.phase;
    e.to = p;
    s.phase = p;
    if (is_call_phase(p))
        s.call_start = e.ts;
    md_.publish(e);
}

void PhaseController::open_calls()
{
    for (const Instrument& in : ref_.instruments()) {
        set_phase(in.id, Phase::PreOpen);
        hooks_.begin_call(in.id, Phase::PreOpen);
    }
}

void PhaseController::end_call(InstrId id, AuctionKind kind)
{
    State& s = st_[size_t(id)];
    Ts started = s.call_start;
    Price trigger = s.trigger_px;
    s.trigger_px = kNoPrice;
    hooks_.uncross(id, kind, started, trigger);
    set_phase(id, kind == AuctionKind::Closing ? Phase::PostClose : Phase::Continuous);
}

void PhaseController::interrupt(InstrId id, Price trigger_px)
{
    State& s = st_[size_t(id)];
    if (s.phase != Phase::Continuous)
        return;
    s.interruptions++;
    s.trigger_px = trigger_px;
    set_phase(id, Phase::VolatilityAuction);
    hooks_.begin_call(id, Phase::VolatilityAuction);
    Ts end = timers_.now() + cfg_.volatility_call + random_end(s);
    if (end >= cfg_.closing_call) {
        // The closing call takes over; no separate uncross.
        s.end.reset();
        return;
    }
    s.end = timers_.at(end, [this, id] { end_call(id, AuctionKind::Volatility); });
}

void PhaseController::start_closing_call()
{
    for (const Instrument& in : ref_.instruments()) {
        State& s = st_[size_t(in.id)];
        if (s.phase == Phase::PreOpen) {
            // never opened; leave it to its own opening timer
            continue;
        }
        s.trigger_px = kNoPrice;
        set_phase(in.id, Phase::ClosingAuction);
        hooks_.begin_call(in.id, Phase::ClosingAuction);
        InstrId id = in.id;
        s.end = timers_.at(cfg_.closing_uncross + random_end(s), [this, id] { end_call(id, AuctionKind::Closing); });
    }
}
