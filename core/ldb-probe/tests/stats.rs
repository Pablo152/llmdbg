//! The aggregates against naive exact computations: frequent values,
//! distinct counts, extremes, quantiles (exact and from the histogram),
//! outliers, and the histogram buckets themselves.

use ldb_probe::num::{bucket, key, key_hi, key_lo, HALF, NB};
use ldb_probe::report::{counter_order, distinct, outliers, quantile, top_order};
use ldb_probe::stats::{add, cell, count, Stats, EMPTY_COUNTER, EMPTY_STATS};
use ldb_probe::*;
use std::collections::{BTreeMap, HashMap};

/// xorshift64*: deterministic test data.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn text_of(cls: u8, bits: u64) -> String {
    match cls {
        C_SIGNED => (bits as i64).to_string(),
        C_FLOAT => format!("{:?}", f64::from_bits(bits)),
        _ => format!("{bits}"),
    }
}

fn feed(vals: &[(u8, u64)]) -> Box<Stats> {
    let mut st = Box::new(EMPTY_STATS);
    for (i, &(cls, bits)) in vals.iter().enumerate() {
        add(&mut st, i as u64 + 1, cell(cls, bits, text_of(cls, bits).as_bytes(), false));
    }
    st
}

#[test]
fn frequent_values_exact_while_few() {
    let mut r = Rng(7);
    let vals: Vec<(u8, u64)> = (0..500).map(|_| (C_SIGNED, (r.below(10) as i64 - 5) as u64)).collect();
    let st = feed(&vals);
    let mut truth: HashMap<u64, (u64, u64)> = HashMap::new();
    for (i, v) in vals.iter().enumerate() {
        let e = truth.entry(v.1).or_insert((0, i as u64 + 1));
        e.0 += 1;
    }
    assert_eq!(st.evictions, 0);
    assert_eq!(st.ntop, truth.len());
    let order = top_order(&st);
    let mut prev: Option<(u64, u64)> = None;
    for &i in order.iter().take(st.ntop) {
        let s = &st.top[i];
        let (c, first) = truth[&s.cell.bits];
        assert_eq!((s.count, s.err, s.first), (c, 0, first));
        if let Some((pc, pf)) = prev {
            assert!(pc > c || (pc == c && pf < first), "order");
        }
        prev = Some((c, first));
    }
    let d = distinct(&st);
    assert_eq!(d, report::Distinct { n: truth.len() as u64, exact: true });
}

#[test]
fn space_saving_guarantees() {
    let mut r = Rng(11);
    // A skewed stream: a few heavy values among many light ones.
    let mut vals = Vec::new();
    for _ in 0..5000 {
        let v = if r.below(4) == 0 { 1000 + r.below(3) } else { r.below(400) };
        vals.push((C_UNSIGNED, v));
    }
    let st = feed(&vals);
    let mut truth: HashMap<u64, u64> = HashMap::new();
    for v in &vals {
        *truth.entry(v.1).or_default() += 1;
    }
    let n = vals.len() as u64;
    assert!(st.evictions > 0);
    for s in st.top.iter().take(st.ntop) {
        let t = truth[&s.cell.bits];
        assert!(s.count >= t && s.count - s.err <= t, "count {} err {} true {t}", s.count, s.err);
    }
    for (v, c) in &truth {
        if *c > n / TOP as u64 {
            assert!(st.top.iter().take(st.ntop).any(|s| s.cell.bits == *v), "heavy value {v} ({c} of {n}) missing");
        }
    }
    let d = distinct(&st);
    let real = truth.len() as f64;
    assert!(!d.exact);
    assert!((d.n as f64 - real).abs() / real < 0.6, "distinct {} vs {real}", d.n);
}

#[test]
fn distinct_estimate_large() {
    let vals: Vec<(u8, u64)> = (0..20000u64).map(|i| (C_UNSIGNED, i * 7919)).collect();
    let st = feed(&vals);
    let d = distinct(&st);
    assert!(!d.exact);
    let err = (d.n as f64 - 20000.0).abs() / 20000.0;
    assert!(err < 0.6, "estimate {} for 20000", d.n);
}

#[test]
fn extremes_and_exact_quantiles() {
    let mut r = Rng(3);
    for &cls in &[C_SIGNED, C_UNSIGNED, C_FLOAT] {
        for n in [1usize, 2, 3, 10, 100, EXACT] {
            let vals: Vec<(u8, u64)> = (0..n)
                .map(|_| {
                    let b = match cls {
                        C_SIGNED => (r.below(2001) as i64 - 1000) as u64,
                        C_FLOAT => ((r.below(20001) as f64 - 10000.0) / 7.0).to_bits(),
                        _ => r.below(50),
                    };
                    (cls, b)
                })
                .collect();
            let st = feed(&vals);
            let mut keys: Vec<(u64, u64)> = vals.iter().enumerate().map(|(i, v)| (key(cls, v.1), i as u64 + 1)).collect();
            keys.sort();
            // Smallest: ascending, earlier hits first among equals.
            for i in 0..st.nlo {
                assert_eq!((st.lo[i].key, st.lo[i].seq), keys[i]);
            }
            let mut desc = keys.clone();
            desc.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            for i in 0..st.nhi {
                assert_eq!((st.hi[i].key, st.hi[i].seq), desc[i]);
            }
            assert_eq!(st.nlo, n.min(EXT));
            for (num, den) in [(1u64, 2u64), (1, 4), (3, 4), (0, 1), (1, 1)] {
                let q = quantile(&st, num, den);
                let want = keys[((n as u64 - 1) * num / den) as usize].0;
                assert!(q.has && q.exact);
                assert_eq!((q.lo, q.hi), (want, want), "cls {cls} n {n} q {num}/{den}");
            }
        }
    }
}

#[test]
fn histogram_quantiles_contain_the_truth() {
    let mut r = Rng(5);
    for &cls in &[C_SIGNED, C_UNSIGNED, C_POINTER, C_FLOAT] {
        for round in 0..20 {
            let n = EXACT + 1 + r.below(3000) as usize;
            let scale = r.below(60) as u32;
            let vals: Vec<(u8, u64)> = (0..n)
                .map(|_| {
                    let m = r.next() >> (64 - scale.max(1));
                    let b = match cls {
                        C_SIGNED => {
                            if r.below(2) == 0 {
                                0u64.wrapping_sub(m)
                            } else {
                                m
                            }
                        }
                        C_FLOAT => {
                            let x = (m as f64) * if r.below(2) == 0 { -1e-3 } else { 1e5 };
                            x.to_bits()
                        }
                        _ => m,
                    };
                    (cls, b)
                })
                .collect();
            let st = feed(&vals);
            let mut keys: Vec<u64> = vals.iter().map(|v| key(cls, v.1)).collect();
            keys.sort();
            for (num, den) in [(1u64, 2u64), (1, 4), (3, 4), (99, 100), (0, 1), (1, 1)] {
                let q = quantile(&st, num, den);
                let want = keys[((n as u64 - 1) * num / den) as usize];
                assert!(q.has && !q.exact);
                assert!(q.lo <= want && want <= q.hi, "cls {cls} round {round} q {num}/{den}: {want:#x} not in {:#x}..{:#x}", q.lo, q.hi);
            }
        }
    }
}

#[test]
fn buckets_are_ordered_and_bound_their_values() {
    let mut r = Rng(9);
    for &cls in &[C_SIGNED, C_UNSIGNED, C_FLOAT] {
        let mut vals: Vec<u64> = (0..20000)
            .map(|_| {
                let shift = r.below(64);
                let m = r.next() >> shift;
                match cls {
                    C_FLOAT => {
                        let e = r.below(2047);
                        (r.next() & 0x800f_ffff_ffff_ffff) | (e << 52)
                    }
                    _ => m,
                }
            })
            .collect();
        vals.extend_from_slice(&[0, 1, 2, 3, u64::MAX, 1 << 63, (1 << 63) - 1, 0x7ff0_0000_0000_0000, 0x8000_0000_0000_0001]);
        let mut ks: Vec<(u64, u64)> = vals.iter().map(|&b| (key(cls, b), b)).collect();
        ks.sort();
        let mut last = 0;
        for &(k, b) in &ks {
            let i = bucket(cls, b);
            assert!(i < NB);
            assert!(i >= last, "cls {cls}: bucket order at {b:#x}");
            last = i;
            assert!(key_lo(cls, i) <= k && k <= key_hi(cls, i), "cls {cls}: {b:#x} (key {k:#x}) outside bucket {i} {:#x}..{:#x}", key_lo(cls, i), key_hi(cls, i));
        }
        assert_eq!(bucket(cls, 0), HALF);
    }
    // Two buckets per power of two: 4 and 5 share one, 6 and 7 the next.
    assert_eq!(bucket(C_UNSIGNED, 4), bucket(C_UNSIGNED, 5));
    assert_eq!(bucket(C_UNSIGNED, 6), bucket(C_UNSIGNED, 7));
    assert_eq!(bucket(C_UNSIGNED, 5) + 1, bucket(C_UNSIGNED, 6));
    assert_eq!(bucket(C_SIGNED, (-1i64) as u64), HALF - (bucket(C_SIGNED, 1) - HALF));
}

#[test]
fn outliers_by_far_fences() {
    let mut vals: Vec<(u8, u64)> = (0..200u64).map(|i| (C_SIGNED, 10 + i % 11)).collect();
    vals.push((C_SIGNED, 4_294_967_295));
    vals.push((C_SIGNED, (-90_000i64) as u64));
    let st = feed(&vals);
    let o = outliers(&st);
    let got: Vec<(i64, u64)> = o.list[..o.n].iter().map(|e| (e.bits as i64, e.seq)).collect();
    assert_eq!(got, vec![(-90_000, 202), (4_294_967_295, 201)]);
    // Uniform data: none.
    let vals: Vec<(u8, u64)> = (0..300u64).map(|i| (C_UNSIGNED, i)).collect();
    assert_eq!(outliers(&feed(&vals)).n, 0);
    // Too few numbers, or doubles: none.
    assert_eq!(outliers(&feed(&[(C_SIGNED, 1), (C_SIGNED, 1_000_000)])).n, 0);
    let vals: Vec<(u8, u64)> = (0..50).map(|i| (C_FLOAT, (i as f64).to_bits())).chain([(C_FLOAT, 1e300f64.to_bits())]).collect();
    assert_eq!(outliers(&feed(&vals)).n, 0);
}

#[test]
fn mixed_classes_and_errors_are_kept_apart() {
    let st = feed(&[(C_SIGNED, 5), (C_TEXT, 0), (C_UNSIGNED, 9), (C_ERROR, 0), (C_SIGNED, 7)]);
    assert_eq!((st.n, st.errors, st.num_cls, st.nnum, st.mixed), (5, 1, C_SIGNED, 2, 1));
}

#[test]
fn counters_order_and_saturate() {
    let mut c = EMPTY_COUNTER;
    let mut truth: BTreeMap<u64, u64> = BTreeMap::new();
    let mut r = Rng(1);
    for seq in 1..=100u64 {
        let k = r.below(5);
        count(&mut c, seq, k);
        *truth.entry(k).or_default() += 1;
    }
    assert_eq!(c.evictions, 0);
    assert_eq!(c.distinct as usize, truth.len());
    let o = counter_order(&c);
    let counts: Vec<u64> = o.iter().take(c.n).map(|&i| c.slots[i].count).collect();
    let mut want: Vec<u64> = truth.values().copied().collect();
    want.sort_by(|a, b| b.cmp(a));
    assert_eq!(counts, want);
    // More keys than slots: bounded, counts never below the truth.
    for seq in 101..=400u64 {
        count(&mut c, seq, seq);
    }
    assert_eq!(c.n, SLOTS);
    assert!(c.evictions > 0);
    assert_eq!(c.total, 400);
}
