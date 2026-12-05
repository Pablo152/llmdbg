//! The per-hit protocol: what the engine asks for, when it stops, what it
//! keeps.

use ldb_probe::engine::{self, capture, cond, end, hit, path, plan_of, retained, when, Ask, Engine};
use ldb_probe::spec::parse;
use ldb_probe::*;

fn engine_for(text: &str, budget: u64) -> Box<Engine> {
    let sp = parse(text.as_bytes()).unwrap();
    Box::new(engine::new(plan_of(&sp, budget)))
}

fn int(e: &mut Engine, v: i64) -> Ask {
    capture(e, C_SIGNED, v as u64, v.to_string().as_bytes(), false).unwrap()
}

#[test]
fn captures_then_stop_after() {
    let mut e = engine_for("probe f\ncapture a, b\nstop after 3 hits", 0);
    for i in 1..=3i64 {
        assert_eq!(hit(&mut e, 0, 7, 0x1000).unwrap(), Ask::Capture { probe: 0, k: 0 });
        assert_eq!(int(&mut e, i), Ask::Capture { probe: 0, k: 1 });
        let r = int(&mut e, 10 * i);
        if i < 3 {
            assert_eq!(r, Ask::Resume);
        } else {
            assert_eq!(r, Ask::Stop { reason: R_AFTER });
        }
    }
    assert!(engine::ended(&e));
    assert_eq!(e.seq, 3);
    assert_eq!(e.stop_probe, 0);
    assert_eq!(e.stop_seq, 3);
    assert_eq!(hit(&mut e, 0, 7, 0x1000), Err(Error::Finished));
    let p = &e.probes[0];
    assert_eq!((p.hits, p.recorded, p.nfirst, p.nlast), (3, 3, 3, 3));
    assert_eq!(p.first[2].cells[1].bits, 30);
    assert_eq!(p.first[1].nth, 2);
    assert_eq!(p.first[1].thread, 7);
    assert_eq!(p.threads.n, 1);
    assert_eq!(p.threads.slots[0].count, 3);
    assert_eq!(p.stats[0].nnum, 3);
}

#[test]
fn conditions_and_budget() {
    let mut e = engine_for("probe f\nif x\ncapture a", 5);
    // false, error, true, false, true: the budget of 5 hits ends it.
    let verdicts = [V_FALSE, V_ERROR, V_TRUE, V_FALSE, V_TRUE];
    for (i, v) in verdicts.iter().enumerate() {
        assert_eq!(hit(&mut e, 0, 1, 0).unwrap(), Ask::Cond { probe: 0 });
        let r = cond(&mut e, *v).unwrap();
        if *v == V_TRUE {
            assert_eq!(r, Ask::Capture { probe: 0, k: 0 });
            let r = int(&mut e, i as i64);
            if i == 4 {
                assert_eq!(r, Ask::Stop { reason: R_BUDGET });
            } else {
                assert_eq!(r, Ask::Resume);
            }
        } else {
            assert_eq!(r, Ask::Resume);
        }
    }
    let p = &e.probes[0];
    assert_eq!((p.hits, p.recorded, p.cond_false, p.cond_errors), (5, 2, 2, 1));
    assert_eq!(e.seq, 2);
    // A budget reached on a false condition stops too.
    let mut e = engine_for("probe f\nif x", 1);
    hit(&mut e, 0, 1, 0).unwrap();
    assert_eq!(cond(&mut e, V_FALSE).unwrap(), Ask::Stop { reason: R_BUDGET });
}

#[test]
fn limits_disable_then_stop() {
    let mut e = engine_for("probe f\nlimit 2\nprobe g\nlimit 1", 0);
    assert_eq!(hit(&mut e, 0, 1, 0).unwrap(), Ask::Resume);
    assert_eq!(hit(&mut e, 0, 1, 0).unwrap(), Ask::Disable { probe: 0 });
    // A hit queued before the breakpoint was removed is counted as late.
    assert_eq!(hit(&mut e, 0, 1, 0).unwrap(), Ask::Resume);
    assert_eq!(e.probes[0].late, 1);
    assert_eq!(hit(&mut e, 1, 1, 0).unwrap(), Ask::Stop { reason: R_LIMITS });
    // With `stop at exit` the program runs on after the last limit.
    let mut e = engine_for("probe f\nlimit 1\nstop at exit", 0);
    assert_eq!(hit(&mut e, 0, 1, 0).unwrap(), Ask::Disable { probe: 0 });
    assert!(!engine::ended(&e));
    assert_eq!(end(&mut e, R_EXITED), Ask::Stop { reason: R_EXITED });
    assert_eq!(e.reason, R_EXITED);
    assert_eq!(end(&mut e, R_DEADLINE), Ask::Stop { reason: R_EXITED });
}

#[test]
fn stop_when_at_its_probe_only() {
    let mut e = engine_for("probe f\ncapture a\nprobe g\nstop when a > 2 at p1 or when b at p2", 0);
    // g: only the second condition applies.
    assert_eq!(hit(&mut e, 1, 1, 0).unwrap(), Ask::When { probe: 1, k: 1 });
    assert_eq!(when(&mut e, V_ERROR).unwrap(), Ask::Resume);
    assert_eq!(e.probes[1].when_errors, 1);
    // f: the first.
    hit(&mut e, 0, 1, 0).unwrap();
    assert_eq!(int(&mut e, 1), Ask::When { probe: 0, k: 0 });
    assert_eq!(when(&mut e, V_FALSE).unwrap(), Ask::Resume);
    hit(&mut e, 0, 1, 0).unwrap();
    assert_eq!(int(&mut e, 3), Ask::When { probe: 0, k: 0 });
    assert_eq!(when(&mut e, V_TRUE).unwrap(), Ask::Stop { reason: R_WHEN });
    assert_eq!(e.stop_when, 0);
    assert_eq!(e.stop_probe, 0);
    // The hit where it held is recorded.
    assert_eq!(e.seq, 3);
    assert_eq!(e.probes[0].recorded, 2);
}

#[test]
fn every_probe_stop_when_and_paths() {
    let mut e = engine_for("probe f\nbt 4\nprobe g\nbt 4\nstop when z", 0);
    assert_eq!(hit(&mut e, 0, 1, 0).unwrap(), Ask::Path { probe: 0, depth: 4 });
    assert_eq!(path(&mut e, 0xaa).unwrap(), Ask::When { probe: 0, k: 0 });
    assert_eq!(when(&mut e, V_FALSE).unwrap(), Ask::Resume);
    assert_eq!(hit(&mut e, 1, 2, 0).unwrap(), Ask::Path { probe: 1, depth: 4 });
    assert_eq!(path(&mut e, 0xbb).unwrap(), Ask::When { probe: 1, k: 0 });
    assert_eq!(when(&mut e, V_FALSE).unwrap(), Ask::Resume);
    assert_eq!(e.probes[0].paths.slots[0].key, 0xaa);
    assert_eq!(e.probes[1].paths.slots[0].key, 0xbb);
}

#[test]
fn out_of_turn_inputs_change_nothing() {
    let mut e = engine_for("probe f\nif x\ncapture a", 0);
    let before = format!("{e:?}");
    assert_eq!(capture(&mut e, C_SIGNED, 1, b"1", false), Err(Error::Phase));
    assert_eq!(cond(&mut e, V_TRUE), Err(Error::Phase));
    assert_eq!(path(&mut e, 1), Err(Error::Phase));
    assert_eq!(when(&mut e, V_TRUE), Err(Error::Phase));
    assert_eq!(hit(&mut e, 1, 0, 0), Err(Error::BadProbe));
    assert_eq!(format!("{e:?}"), before);
    assert_eq!(hit(&mut e, 0, 0, 0).unwrap(), Ask::Cond { probe: 0 });
    let mid = format!("{e:?}");
    assert_eq!(cond(&mut e, 9), Err(Error::BadValue));
    assert_eq!(hit(&mut e, 0, 0, 0), Err(Error::Phase));
    assert_eq!(format!("{e:?}"), mid);
    assert_eq!(cond(&mut e, V_TRUE).unwrap(), Ask::Capture { probe: 0, k: 0 });
    assert_eq!(capture(&mut e, 99, 1, b"1", false), Err(Error::BadValue));
    // The deadline in the middle of a hit drops it.
    assert_eq!(end(&mut e, R_DEADLINE), Ask::Stop { reason: R_DEADLINE });
    assert_eq!(e.seq, 0);
    assert_eq!(capture(&mut e, C_SIGNED, 1, b"1", false), Err(Error::Finished));
}

#[test]
fn rows_first_last_and_retained() {
    let mut e = engine_for("probe f\ncapture v", 0);
    // Values 0..20, with one large value at hit 11 and the smallest at 15.
    for i in 1..=20i64 {
        hit(&mut e, 0, 1, 0).unwrap();
        let v = match i {
            11 => 1000,
            15 => -5,
            _ => i % 3,
        };
        assert_eq!(int(&mut e, v), Ask::Resume);
    }
    let p = &e.probes[0];
    let firsts: Vec<u64> = p.first.iter().map(|r| r.seq).collect();
    assert_eq!(firsts, (1..=8).collect::<Vec<_>>());
    let mut lasts: Vec<u64> = p.last.iter().map(|r| r.seq).collect();
    lasts.sort();
    assert_eq!(lasts, (13..=20).collect::<Vec<_>>());
    assert!(retained(&e, 1) && retained(&e, 8) && retained(&e, 13) && retained(&e, 20));
    // Extremes: 11 (largest) and 15 (smallest).
    assert!(retained(&e, 11));
    assert!(retained(&e, 15));
    assert!(!retained(&e, 10));
    assert!(!retained(&e, 0));
    assert!(!retained(&e, 21));
}

#[test]
fn error_values_and_text_cutting() {
    let mut e = engine_for("probe f\ncapture s", 0);
    let long = "x".repeat(100);
    hit(&mut e, 0, 1, 0).unwrap();
    capture(&mut e, C_TEXT, 0, long.as_bytes(), false).unwrap();
    hit(&mut e, 0, 1, 0).unwrap();
    capture(&mut e, C_ERROR, 0, b"<unreadable memory at 0x8>", false).unwrap();
    let st = &e.probes[0].stats[0];
    assert_eq!((st.n, st.errors, st.nnum, st.ntop), (2, 1, 0, 2));
    let c = e.probes[0].first[0].cells[0];
    assert_eq!(c.len as usize, TEXT);
    assert!(c.cut);
    assert_eq!(engine::capture_class(&e, 0, 0), C_TEXT);
}
