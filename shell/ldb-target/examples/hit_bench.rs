//! Cost of one breakpoint hit through ldb-target (what a probe pays before any work of
//! its own): `hit_bench <program> <hex address> [hw|sw] [args...]` runs the program with a
//! breakpoint at the address, resuming at every hit until it exits, and prints the time
//! per hit.

use ldb_target::{LaunchOptions, StopEvent, Target};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let addr = u64::from_str_radix(a[2].trim_start_matches("0x"), 16).expect("address");
    let hw = a.get(3).map(|s| s == "hw").unwrap_or(true);
    let mut o = LaunchOptions::new(&a[1]);
    o.args = a.iter().skip(4).map(Into::into).collect();
    let mut t = Target::launch(o).expect("launch");
    let _id = if hw { t.insert_hw_breakpoint(addr) } else { t.insert_breakpoint(addr) }.expect("breakpoint");
    round_trips(&t);
    let deadline = Instant::now() + Duration::from_secs(600);
    let t0 = Instant::now();
    let mut hits = 0u64;
    loop {
        match t.resume_regs(deadline).expect("resume") {
            (StopEvent::Breakpoint { .. }, _) => hits += 1,
            (StopEvent::Exited { .. }, _) => break,
            (e, _) => panic!("{e:?}"),
        }
    }
    let s = t0.elapsed().as_secs_f64();
    println!("{} breakpoint: {hits} hits in {s:.3} s: {:.1} us per hit", if hw { "hardware" } else { "software" }, s * 1e6 / hits.max(1) as f64);
}

/// Round trips to the tracer thread: `state()` does nothing else.
#[allow(dead_code)]
fn round_trips(t: &Target) {
    let t0 = Instant::now();
    for _ in 0..20000 {
        let _ = t.state();
    }
    println!("tracer-thread round trip: {:.1} us", t0.elapsed().as_secs_f64() * 1e6 / 20000.0);
}
