//! What the tables say: frequent values in report order, distinct counts,
//! quantiles, outliers. Computed when an experiment is reported, from the
//! fixed-size aggregates of `stats`; nothing here changes them.
//!
//! Orders are total, so reports are deterministic: frequent values and
//! counter slots by count (descending), then by the hit that brought them
//! (ascending).
//!
//! Quantiles are exact while a capture has seen at most `EXACT` numbers
//! (the lower one of the two middle values for an even count). Beyond that
//! they come from the histogram: the bucket holding the rank, as a key
//! range clamped to the smallest and largest values seen, so the true
//! quantile is inside `lo..=hi`.
//!
//! Outliers (integer classes, at least 8 numbers): the kept extremes beyond
//! Tukey's far fences, `q1 - 3 * iqr` and `q3 + 3 * iqr` (with `iqr` at
//! least 1), computed from the outer bounds of the quartiles.

use crate::num::{is_integral, key_hi, key_lo, NB};
use crate::stats::{CSlot, Counter, Ext, Slot, Stats, EMPTY_EXT};
use crate::{EXACT, EXT, KMV, SLOTS, TOP};

/// A distinct-value count: exact, or an estimate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Distinct {
    pub n: u64,
    pub exact: bool,
}

/// The number of distinct values of a capture.
pub fn distinct(st: &Stats) -> Distinct {
    if st.nkmv < KMV {
        return Distinct { n: st.nkmv as u64, exact: true };
    }
    let h = st.kmv[KMV - 1];
    if h == 0 {
        return Distinct { n: KMV as u64, exact: false };
    }
    let est = match (u64::MAX / h).checked_mul((KMV - 1) as u64) {
        Some(x) => x,
        None => u64::MAX,
    };
    Distinct { n: if est < KMV as u64 { KMV as u64 } else { est }, exact: false }
}

/// Slot `a` comes before slot `b` in a report.
fn slot_before(a: &Slot, b: &Slot) -> bool {
    a.count > b.count || (a.count == b.count && a.first < b.first)
}

/// Moves `order[i]` down to its place among `order[..i]`.
fn insert_top(order: &mut [usize; TOP], top: &[Slot; TOP], i: usize) {
    let mut j = i;
    while j > 0 && j < TOP && order[j] < TOP && order[j - 1] < TOP && slot_before(&top[order[j]], &top[order[j - 1]]) {
        let t = order[j];
        order[j] = order[j - 1];
        order[j - 1] = t;
        j -= 1;
    }
}

fn sort_top(order: &mut [usize; TOP], top: &[Slot; TOP], n: usize) {
    let mut i = 1;
    while i < n && i < TOP {
        insert_top(order, top, i);
        i += 1;
    }
}

fn identity_top(n: usize) -> [usize; TOP] {
    let mut o = [TOP; TOP];
    let mut i = 0;
    while i < n && i < TOP {
        o[i] = i;
        i += 1;
    }
    o
}

/// The frequent-value slots of `st` in report order (`TOP` past the end).
pub fn top_order(st: &Stats) -> [usize; TOP] {
    let n = if st.ntop <= TOP { st.ntop } else { TOP };
    let mut o = identity_top(n);
    sort_top(&mut o, &st.top, n);
    o
}

fn cslot_before(a: &CSlot, b: &CSlot) -> bool {
    a.count > b.count || (a.count == b.count && a.first < b.first)
}

fn insert_slot(order: &mut [usize; SLOTS], s: &[CSlot; SLOTS], i: usize) {
    let mut j = i;
    while j > 0 && j < SLOTS && order[j] < SLOTS && order[j - 1] < SLOTS && cslot_before(&s[order[j]], &s[order[j - 1]]) {
        let t = order[j];
        order[j] = order[j - 1];
        order[j - 1] = t;
        j -= 1;
    }
}

fn sort_slots(order: &mut [usize; SLOTS], s: &[CSlot; SLOTS], n: usize) {
    let mut i = 1;
    while i < n && i < SLOTS {
        insert_slot(order, s, i);
        i += 1;
    }
}

fn identity_slots(n: usize) -> [usize; SLOTS] {
    let mut o = [SLOTS; SLOTS];
    let mut i = 0;
    while i < n && i < SLOTS {
        o[i] = i;
        i += 1;
    }
    o
}

/// The slots of a counter in report order (`SLOTS` past the end).
pub fn counter_order(c: &Counter) -> [usize; SLOTS] {
    let n = if c.n <= SLOTS { c.n } else { SLOTS };
    let mut o = identity_slots(n);
    sort_slots(&mut o, &c.slots, n);
    o
}

// ---------------------------------------------------------------------------
// Quantiles

/// A quantile: the key range it lies in (`lo == hi` when exact).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quant {
    pub has: bool,
    pub exact: bool,
    pub lo: u64,
    pub hi: u64,
}

const NO_QUANT: Quant = Quant { has: false, exact: false, lo: 0, hi: 0 };

/// The rank `(n - 1) * num / den` (0-based).
pub fn rank(n: u64, num: u64, den: u64) -> u64 {
    if n == 0 || den == 0 {
        return 0;
    }
    let m = n - 1;
    match m.checked_mul(num) {
        Some(x) => x / den,
        None => m / den * num,
    }
}

/// Moves `a[i]` down to its place among `a[..i]` (ascending).
fn insert_key(a: &mut [u64; EXACT], i: usize) {
    let mut j = i;
    while j > 0 && j < EXACT && a[j] < a[j - 1] {
        let t = a[j];
        a[j] = a[j - 1];
        a[j - 1] = t;
        j -= 1;
    }
}

/// Sorts `a[..n]` ascending.
pub fn sort_keys(a: &mut [u64; EXACT], n: usize) {
    let mut i = 1;
    while i < n && i < EXACT {
        insert_key(a, i);
        i += 1;
    }
}

/// The quantile `num / den` of the numbers of `st` (`1 / 2`: the median).
pub fn quantile(st: &Stats, num: u64, den: u64) -> Quant {
    if st.nnum == 0 || den == 0 || num > den {
        return NO_QUANT;
    }
    if st.nnum <= EXACT as u64 {
        exact_quantile(st, num, den)
    } else {
        hist_quantile(st, num, den)
    }
}

fn exact_quantile(st: &Stats, num: u64, den: u64) -> Quant {
    let n = st.nnum as usize;
    let mut a = st.exact;
    sort_keys(&mut a, n);
    let r = rank(st.nnum, num, den) as usize;
    if r >= EXACT {
        return NO_QUANT;
    }
    Quant { has: true, exact: true, lo: a[r], hi: a[r] }
}

/// The bucket holding the value of rank `r` (0-based).
pub fn find_rank(hist: &[u32; NB], r: u64) -> usize {
    let mut acc: u64 = 0;
    let mut i = 0;
    while i < NB {
        acc += hist[i] as u64;
        if acc > r {
            return i;
        }
        i += 1;
    }
    NB - 1
}

fn hist_quantile(st: &Stats, num: u64, den: u64) -> Quant {
    let r = rank(st.nnum, num, den);
    let b = find_rank(&st.hist, r);
    let cls = st.num_cls;
    let mut lo = key_lo(cls, b);
    let mut hi = key_hi(cls, b);
    if st.nlo > 0 && lo < st.lo[0].key {
        lo = st.lo[0].key;
    }
    if st.nhi > 0 && hi > st.hi[0].key {
        hi = st.hi[0].key;
    }
    if lo > hi {
        lo = hi;
    }
    Quant { has: true, exact: false, lo, hi }
}

// ---------------------------------------------------------------------------
// Outliers

/// Outliers of a capture: the extremes beyond the far fences, the low ones
/// ascending, then the high ones descending.
#[derive(Clone, Copy, Debug)]
pub struct Outliers {
    pub n: usize,
    pub list: [Ext; 8],
    pub lo_fence: u64,
    pub hi_fence: u64,
}

const NO_OUTLIERS: Outliers = Outliers { n: 0, list: [EMPTY_EXT; 8], lo_fence: 0, hi_fence: 0 };

/// Fewest numbers for outliers to be computed.
pub const MIN_FOR_OUTLIERS: u64 = 8;

pub fn outliers(st: &Stats) -> Outliers {
    if !is_integral(st.num_cls) || st.nnum < MIN_FOR_OUTLIERS {
        return NO_OUTLIERS;
    }
    let q1 = quantile(st, 1, 4);
    let q3 = quantile(st, 3, 4);
    if !q1.has || !q3.has || q3.hi < q1.lo {
        return NO_OUTLIERS;
    }
    let iqr = q3.hi - q1.lo;
    let spread = match iqr.checked_mul(3) {
        Some(x) => {
            if x == 0 {
                1
            } else {
                x
            }
        }
        None => u64::MAX,
    };
    let hi_fence = match q3.hi.checked_add(spread) {
        Some(x) => x,
        None => u64::MAX,
    };
    let lo_fence = if q1.lo > spread { q1.lo - spread } else { 0 };
    let mut o = NO_OUTLIERS;
    o.lo_fence = lo_fence;
    o.hi_fence = hi_fence;
    let nlo = if st.nlo <= EXT { st.nlo } else { EXT };
    let nhi = if st.nhi <= EXT { st.nhi } else { EXT };
    let o2 = take_low(st, o, nlo);
    take_high(st, o2, nhi)
}

fn take_low(st: &Stats, o: Outliers, n: usize) -> Outliers {
    let mut r = o;
    let mut i = 0;
    while i < n && i < EXT {
        if st.lo[i].key < r.lo_fence && r.n < 8 {
            r.list[r.n] = st.lo[i];
            r.n += 1;
        }
        i += 1;
    }
    r
}

fn take_high(st: &Stats, o: Outliers, n: usize) -> Outliers {
    let mut r = o;
    let mut i = 0;
    while i < n && i < EXT {
        if st.hi[i].key > r.hi_fence && r.n < 8 {
            r.list[r.n] = st.hi[i];
            r.n += 1;
        }
        i += 1;
    }
    r
}

// ---------------------------------------------------------------------------
// Hits a capture's tables name

/// Hit `seq` brought a frequent value of `st`, or is one of its extremes.
pub fn stats_names(st: &Stats, seq: u64) -> bool {
    if top_names(st, seq) {
        return true;
    }
    if ext_names(&st.lo, st.nlo, seq) {
        return true;
    }
    ext_names(&st.hi, st.nhi, seq)
}

fn top_names(st: &Stats, seq: u64) -> bool {
    let mut i = 0;
    while i < st.ntop && i < TOP {
        if st.top[i].first == seq {
            return true;
        }
        i += 1;
    }
    false
}

fn ext_names(a: &[Ext; EXT], n: usize, seq: u64) -> bool {
    let mut i = 0;
    while i < n && i < EXT {
        if a[i].seq == seq {
            return true;
        }
        i += 1;
    }
    false
}
