//! Random drives of the engine and random experiment texts: no panic, every
//! table within its bound, the counts consistent, and the same inputs giving
//! the same state and report.

use ldb_probe::engine::{self, capture, cond, end, hit, path, plan_of, retained, when, Ask, Engine};
use ldb_probe::report::{counter_order, distinct, outliers, quantile, top_order};
use ldb_probe::spec::parse;
use ldb_probe::*;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

const SPECS: &[&str] = &[
    "probe f\ncapture a, b, c\nbt 5\nstop after 400 hits",
    "probe f\nif x\ncapture a\nlimit 30\nprobe g\ncapture s\nbt\nlimit 50\nstop at exit",
    "probe f\nif x\ncapture a, b, c, d, e, f\nprobe g\nif y\nstop when z at p2 or when w or after 7 of p1",
    "probe a\nprobe b\nprobe c\nprobe d\nprobe e\nprobe f\nprobe g\nprobe h\nstop after 1000",
    "probe f\ncapture v\nbacktrace 64",
];

fn random_value(r: &mut Rng) -> (u8, u64, Vec<u8>, bool) {
    let cls = [C_SIGNED, C_UNSIGNED, C_POINTER, C_FLOAT, C_TEXT, C_ERROR, C_NONE, 9][r.below(8) as usize];
    let bits = match r.below(4) {
        0 => r.below(10),
        1 => r.next(),
        2 => u64::MAX - r.below(3),
        _ => 1u64 << r.below(64),
    };
    let len = r.below(80) as usize;
    let text: Vec<u8> = (0..len).map(|_| r.below(256) as u8).collect();
    (cls, bits, text, r.below(5) == 0)
}

/// One random drive: mostly well-formed answers, sometimes wrong ones.
fn drive(seed: u64, steps: usize) -> (Box<Engine>, Vec<String>) {
    let mut r = Rng(seed | 1);
    let sp = parse(SPECS[(seed % SPECS.len() as u64) as usize].as_bytes()).unwrap();
    let budget = if r.below(3) == 0 { r.below(500) } else { 0 };
    let mut e = Box::new(engine::new(plan_of(&sp, budget)));
    let mut log = Vec::new();
    let mut ask = Ask::Resume;
    let mut stopped = 0;
    for _ in 0..steps {
        let wild = r.below(20) == 0;
        let res = match (ask, wild) {
            (Ask::Cond { .. }, false) => cond(&mut e, [V_TRUE, V_FALSE, V_ERROR][r.below(3) as usize]),
            (Ask::Capture { .. }, false) => {
                let (c, b, t, cut) = random_value(&mut r);
                capture(&mut e, c, b, &t, cut)
            }
            (Ask::Path { .. }, false) => path(&mut e, r.below(20)),
            (Ask::When { .. }, false) => when(&mut e, [V_TRUE, V_FALSE, V_FALSE, V_FALSE, V_FALSE, V_FALSE, V_FALSE, V_ERROR][r.below(8) as usize]),
            (Ask::Resume | Ask::Disable { .. }, false) => hit(&mut e, r.below(9) as usize, r.below(4) as u32, r.next()),
            _ => match r.below(300) {
                0 => Ok(end(&mut e, R_DEADLINE + r.below(3) as u8)),
                1..=20 => cond(&mut e, r.below(4) as u8),
                21..=40 => {
                    let (c, b, t, cut) = random_value(&mut r);
                    capture(&mut e, c, b, &t, cut)
                }
                41..=60 => path(&mut e, r.next()),
                61..=80 => when(&mut e, r.below(4) as u8),
                _ => hit(&mut e, r.below(10) as usize, r.below(4) as u32, r.next()),
            },
        };
        if engine::ended(&e) {
            stopped += 1;
        }
        match res {
            Ok(a) => {
                ask = a;
                log.push(format!("{a:?}"));
            }
            Err(x) => log.push(format!("err {x:?}")),
        }
        check(&e);
        // After the end, a few more inputs (all refused), then stop.
        if stopped > 20 {
            break;
        }
    }
    (e, log)
}

/// Bounds and counting invariants of any engine state.
fn check(e: &Engine) {
    let mut recorded = 0;
    for p in 0..MAX_PROBES {
        let ps = &e.probes[p];
        assert!(ps.recorded <= ps.hits);
        assert!(ps.recorded + ps.cond_false + ps.cond_errors <= ps.hits);
        assert!(ps.nfirst <= ROWS && ps.nfirst as u64 == ps.recorded.min(ROWS as u64));
        assert!(ps.nlast == ps.recorded);
        assert!(ps.paths.n <= SLOTS && ps.threads.n <= SLOTS);
        assert_eq!(ps.threads.total, ps.recorded);
        recorded += ps.recorded;
        for st in &ps.stats {
            assert!(st.ntop <= TOP && st.nkmv <= KMV && st.nlo <= EXT && st.nhi <= EXT);
            assert!(st.errors <= st.n && st.nnum + st.mixed <= st.n);
            assert!(st.n <= ps.recorded);
            let hist: u64 = st.hist.iter().map(|&c| c as u64).sum();
            assert_eq!(hist, st.nnum);
            let counted: u64 = st.top.iter().take(st.ntop).map(|s| s.count).sum();
            assert_eq!(counted, st.n, "Space-Saving counts sum to the values seen");
            for w in st.kmv[..st.nkmv].windows(2) {
                assert!(w[0] < w[1]);
            }
            for w in st.lo[..st.nlo].windows(2) {
                assert!(w[0].key <= w[1].key);
            }
            for w in st.hi[..st.nhi].windows(2) {
                assert!(w[0].key >= w[1].key);
            }
            // Reports never panic and stay inside the data.
            let _ = top_order(st);
            let _ = distinct(st);
            let m = quantile(st, 1, 2);
            if m.has && st.nlo > 0 {
                assert!(st.lo[0].key <= m.lo && m.hi <= st.hi[0].key);
            }
            let o = outliers(st);
            assert!(o.n <= 8);
        }
        let _ = counter_order(&ps.paths);
    }
    assert_eq!(recorded, e.seq);
    assert!(e.seq <= e.hits);
}

#[test]
fn random_drives_stay_bounded_and_consistent() {
    // The 300 seeds are independent drives: 16 threads take every 16th seed.
    let per: Vec<(usize, u64)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..16u64)
            .map(|k| {
                s.spawn(move || {
                    let (mut steps, mut recorded) = (0, 0);
                    for seed in (k..300u64).step_by(16) {
                        let (e, log) = drive(seed, 3000);
                        steps += log.len();
                        recorded += e.seq;
                        // The engine is the same size whatever it saw.
                        assert_eq!(std::mem::size_of_val(&*e), std::mem::size_of::<Engine>());
                        let _ = retained(&e, e.seq);
                    }
                    (steps, recorded)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    let steps: usize = per.iter().map(|x| x.0).sum();
    let recorded: u64 = per.iter().map(|x| x.1).sum();
    // The drives went somewhere.
    assert!(steps > 100_000 && recorded > 10_000, "{steps} steps, {recorded} hits recorded");
}

#[test]
fn same_inputs_same_state() {
    for seed in [1u64, 2, 3, 99, 12345] {
        let (a, la) = drive(seed, 5000);
        let (b, lb) = drive(seed, 5000);
        assert_eq!(la, lb);
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        for p in 0..MAX_PROBES {
            for k in 0..MAX_CAPS {
                let (x, y) = (&a.probes[p].stats[k], &b.probes[p].stats[k]);
                assert_eq!(top_order(x), top_order(y));
                assert_eq!(quantile(x, 1, 2), quantile(y, 1, 2));
            }
        }
    }
}

#[test]
fn many_hits_one_probe() {
    // A long run: the engine stays the same size and the counts add up.
    let sp = parse(b"probe f\ncapture v, w\nbt 3").unwrap();
    let mut e = Box::new(engine::new(plan_of(&sp, 0)));
    let mut r = Rng(77);
    for _ in 0..200_000 {
        assert_eq!(hit(&mut e, 0, r.below(3) as u32, 0).unwrap(), Ask::Capture { probe: 0, k: 0 });
        let v = r.below(1000);
        capture(&mut e, C_UNSIGNED, v, v.to_string().as_bytes(), false).unwrap();
        capture(&mut e, C_SIGNED, r.next(), b"x", false).unwrap();
        assert_eq!(path(&mut e, r.below(30)).unwrap(), Ask::Resume);
    }
    check(&e);
    assert_eq!(e.seq, 200_000);
    assert_eq!(e.probes[0].threads.n, 3);
}

#[test]
fn random_texts_never_panic() {
    let mut r = Rng(4242);
    let alphabet = b"probe if where capture bt backtrace limit stop after when at of or as hits exit crash p1 p2 x y 0 12 * : ; , ( ) [ ] ' \" # \n \t";
    for round in 0..20000 {
        let len = r.below(200) as usize;
        let mut t: Vec<u8> = if round % 2 == 0 {
            (0..len).map(|_| alphabet[r.below(alphabet.len() as u64) as usize]).collect()
        } else {
            SPECS[r.below(SPECS.len() as u64) as usize].as_bytes().to_vec()
        };
        // Mutations.
        for _ in 0..r.below(4) {
            if t.is_empty() {
                break;
            }
            let i = r.below(t.len() as u64) as usize;
            match r.below(3) {
                0 => t[i] = r.below(256) as u8,
                1 => {
                    t.remove(i);
                }
                _ => t.insert(i, alphabet[r.below(alphabet.len() as u64) as usize]),
            }
        }
        match parse(&t) {
            Ok(sp) => {
                assert!(sp.n >= 1 && sp.n <= MAX_PROBES);
                for p in &sp.probes[..sp.n] {
                    assert!(p.loc.start <= p.loc.end && p.loc.end as usize <= t.len());
                    assert!(p.ncaps <= MAX_CAPS);
                    for c in &p.caps[..p.ncaps] {
                        assert!(c.start < c.end && c.end as usize <= t.len());
                    }
                }
                assert!(sp.nwhen <= MAX_WHEN);
                let _ = plan_of(&sp, 10);
            }
            Err(e) => assert!(e.start <= e.end && e.end as usize <= t.len(), "{e:?} for {:?}", String::from_utf8_lossy(&t)),
        }
    }
}

#[test]
fn the_engine_has_a_fixed_size() {
    // Every table is an array: the size is a constant, whatever the experiment sees.
    let n = std::mem::size_of::<Engine>();
    eprintln!("Engine: {n} bytes");
    assert!(n < 1 << 20, "{n} bytes");
}
