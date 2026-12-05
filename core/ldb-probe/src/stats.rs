//! Fixed-size aggregates: per capture (`Stats`) the most frequent values, a
//! distinct-value estimate and, for numbers, extremes, an exact buffer and
//! a histogram; per probe (`Counter`) the call paths and threads.
//!
//! Most frequent values: Space-Saving (Metwally, Agrawal, El Abbadi 2005)
//! with `TOP` slots. A value already in a slot is counted there; a new one
//! takes a free slot, or else replaces the slot with the lowest count (the
//! first such slot), inheriting that count plus one, which is recorded as
//! its possible overcount `err`. While no slot was ever replaced every
//! count is exact; afterwards each count is at most `err` too high, and
//! every value seen more than `n / TOP` times is in the table.
//!
//! Distinct values: the `KMV` smallest distinct (spread) hashes are kept;
//! while fewer than `KMV` distinct hashes were seen their number is exact,
//! after that `(KMV - 1) * 2^64 / h_KMV` estimates it (Bar-Yossef et al.,
//! 2002), with a relative standard error of about `1 / sqrt(KMV - 2)`.

use crate::hash::{fnv, spread};
use crate::num::{bucket, is_numeric, key, NB};
use crate::{C_ERROR, C_NONE, EXACT, EXT, KMV, SLOTS, TEXT, TOP};

/// One captured value: its class, bits and text (cut to `TEXT` bytes).
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub cls: u8,
    pub bits: u64,
    /// Hash of the whole text (before cutting).
    pub hash: u64,
    pub text: [u8; TEXT],
    pub len: u8,
    /// The text was longer than `TEXT` (or the shell had already cut it).
    pub cut: bool,
}

pub const EMPTY_CELL: Cell = Cell { cls: C_NONE, bits: 0, hash: 0, text: [0; TEXT], len: 0, cut: false };

/// The cell of a value with text `text`.
pub fn cell(cls: u8, bits: u64, text: &[u8], cut: bool) -> Cell {
    let mut c = EMPTY_CELL;
    c.cls = cls;
    c.bits = bits;
    c.hash = fnv(text);
    let n = copy_text(&mut c.text, text);
    c.len = n as u8;
    c.cut = was_cut(cut, n, text.len());
    c
}

/// The shell cut the text, or it did not fit.
fn was_cut(cut: bool, kept: usize, len: usize) -> bool {
    cut || kept < len
}

/// Copies at most `TEXT` bytes of `src` into `dst`; returns how many.
fn copy_text(dst: &mut [u8; TEXT], src: &[u8]) -> usize {
    let mut i = 0;
    while i < TEXT && i < src.len() {
        dst[i] = src[i];
        i += 1;
    }
    i
}

/// The text of a cell.
pub fn text_of(c: &Cell) -> &[u8] {
    let n = c.len as usize;
    if n <= TEXT {
        &c.text[..n]
    } else {
        &c.text[..]
    }
}

/// A frequent-value slot.
#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub count: u64,
    /// Possible overcount (Space-Saving), 0 while exact.
    pub err: u64,
    /// The first hit (sequence number) that had this value; for a replaced
    /// slot, the hit that took it.
    pub first: u64,
    pub cell: Cell,
}

pub const EMPTY_SLOT: Slot = Slot { count: 0, err: 0, first: 0, cell: EMPTY_CELL };

/// An extreme value and the hit it came from.
#[derive(Clone, Copy, Debug)]
pub struct Ext {
    pub key: u64,
    pub bits: u64,
    pub seq: u64,
}

pub const EMPTY_EXT: Ext = Ext { key: 0, bits: 0, seq: 0 };

/// The aggregate of one capture.
#[derive(Clone, Copy, Debug)]
pub struct Stats {
    /// Values recorded (errors included).
    pub n: u64,
    /// Values that were errors (`C_ERROR`).
    pub errors: u64,
    /// The class of the numbers counted below (`C_NONE` before the first).
    pub num_cls: u8,
    /// Numbers counted (of class `num_cls`).
    pub nnum: u64,
    /// Numbers of another class than `num_cls` (not counted below).
    pub mixed: u64,
    pub top: [Slot; TOP],
    pub ntop: usize,
    /// Slots replaced so far (0: every count is exact).
    pub evictions: u64,
    /// The smallest distinct spread hashes, ascending.
    pub kmv: [u64; KMV],
    pub nkmv: usize,
    /// Keys of the first `EXACT` numbers, in arrival order.
    pub exact: [u64; EXACT],
    pub hist: [u32; NB],
    /// The smallest numbers, ascending (earlier hits first among equals).
    pub lo: [Ext; EXT],
    pub nlo: usize,
    /// The largest numbers, descending (earlier hits first among equals).
    pub hi: [Ext; EXT],
    pub nhi: usize,
}

pub const EMPTY_STATS: Stats = Stats {
    n: 0,
    errors: 0,
    num_cls: C_NONE,
    nnum: 0,
    mixed: 0,
    top: [EMPTY_SLOT; TOP],
    ntop: 0,
    evictions: 0,
    kmv: [0; KMV],
    nkmv: 0,
    exact: [0; EXACT],
    hist: [0; NB],
    lo: [EMPTY_EXT; EXT],
    nlo: 0,
    hi: [EMPTY_EXT; EXT],
    nhi: 0,
};

/// `a + 1`, staying at `u64::MAX`.
pub fn inc(a: u64) -> u64 {
    if a == u64::MAX {
        a
    } else {
        a + 1
    }
}

/// `a + b`, staying at `u64::MAX`.
pub fn add_sat(a: u64, b: u64) -> u64 {
    match a.checked_add(b) {
        Some(s) => s,
        None => u64::MAX,
    }
}

fn inc32(a: u32) -> u32 {
    if a == u32::MAX {
        a
    } else {
        a + 1
    }
}

/// Adds value `c` of hit `seq` to `st`.
pub fn add(st: &mut Stats, seq: u64, c: Cell) {
    st.n = inc(st.n);
    if c.cls == C_ERROR {
        st.errors = inc(st.errors);
    }
    add_top(st, seq, c);
    add_kmv(st, spread(c.hash));
    if is_numeric(c.cls) {
        if st.num_cls == C_NONE {
            st.num_cls = c.cls;
        }
        if st.num_cls == c.cls {
            add_number(st, seq, c.cls, c.bits);
        } else {
            st.mixed = inc(st.mixed);
        }
    }
}

// ---------------------------------------------------------------------------
// Most frequent values

/// The slot holding hash `h` among the first `n`, or `n`.
pub fn find_slot(top: &[Slot; TOP], n: usize, h: u64) -> usize {
    let mut i = 0;
    while i < n && i < TOP {
        if top[i].cell.hash == h {
            return i;
        }
        i += 1;
    }
    n
}

/// The first slot with the lowest count among the first `n` (`n` >= 1).
pub fn min_slot(top: &[Slot; TOP], n: usize) -> usize {
    let mut best = 0;
    let mut i = 1;
    while i < n && i < TOP {
        if top[i].count < top[best].count {
            best = i;
        }
        i += 1;
    }
    best
}

fn add_top(st: &mut Stats, seq: u64, c: Cell) {
    let n = if st.ntop <= TOP { st.ntop } else { TOP };
    let i = find_slot(&st.top, n, c.hash);
    if i < n {
        st.top[i].count = inc(st.top[i].count);
    } else if n < TOP {
        st.top[n] = Slot { count: 1, err: 0, first: seq, cell: c };
        st.ntop = n + 1;
    } else {
        let m = min_slot(&st.top, n);
        let low = st.top[m].count;
        st.top[m] = Slot { count: inc(low), err: low, first: seq, cell: c };
        st.evictions = inc(st.evictions);
    }
}

// ---------------------------------------------------------------------------
// Distinct values

/// The first index among the first `n` whose hash is at least `h`, or `n`.
pub fn kmv_pos(a: &[u64; KMV], n: usize, h: u64) -> usize {
    let mut i = 0;
    while i < n && i < KMV {
        if a[i] >= h {
            return i;
        }
        i += 1;
    }
    n
}

/// Moves `a[at..n-1]` one place up (the last element of a full array is
/// dropped).
fn shift_up(a: &mut [u64; KMV], at: usize, n: usize) {
    let mut j = if n < KMV { n } else { KMV - 1 };
    while j > at {
        a[j] = a[j - 1];
        j -= 1;
    }
}

fn add_kmv(st: &mut Stats, h: u64) {
    let n = if st.nkmv <= KMV { st.nkmv } else { KMV };
    let p = kmv_pos(&st.kmv, n, h);
    if p < n && st.kmv[p] == h {
        return;
    }
    if p >= KMV {
        return;
    }
    shift_up(&mut st.kmv, p, n);
    st.kmv[p] = h;
    if n < KMV {
        st.nkmv = n + 1;
    }
}

// ---------------------------------------------------------------------------
// Numbers

fn add_number(st: &mut Stats, seq: u64, cls: u8, bits: u64) {
    let k = key(cls, bits);
    if st.nnum < EXACT as u64 {
        st.exact[st.nnum as usize] = k;
    }
    st.nnum = inc(st.nnum);
    let b = bucket(cls, bits);
    if b < NB {
        st.hist[b] = inc32(st.hist[b]);
    }
    let e = Ext { key: k, bits, seq };
    let nlo = if st.nlo <= EXT { st.nlo } else { EXT };
    let nhi = if st.nhi <= EXT { st.nhi } else { EXT };
    st.nlo = add_low(&mut st.lo, nlo, e);
    st.nhi = add_high(&mut st.hi, nhi, e);
}

/// Where `e` goes among the `n` smallest (ascending; after equal keys).
fn low_pos(a: &[Ext; EXT], n: usize, k: u64) -> usize {
    let mut i = 0;
    while i < n && i < EXT {
        if k < a[i].key {
            return i;
        }
        i += 1;
    }
    n
}

/// Where `e` goes among the `n` largest (descending; after equal keys).
fn high_pos(a: &[Ext; EXT], n: usize, k: u64) -> usize {
    let mut i = 0;
    while i < n && i < EXT {
        if k > a[i].key {
            return i;
        }
        i += 1;
    }
    n
}

fn shift_ext(a: &mut [Ext; EXT], at: usize, n: usize) {
    let mut j = if n < EXT { n } else { EXT - 1 };
    while j > at {
        a[j] = a[j - 1];
        j -= 1;
    }
}

/// Inserts `e` into the `n` smallest; returns the new count.
fn add_low(a: &mut [Ext; EXT], n: usize, e: Ext) -> usize {
    let p = low_pos(a, n, e.key);
    if p >= EXT {
        return n;
    }
    shift_ext(a, p, n);
    a[p] = e;
    if n < EXT {
        n + 1
    } else {
        n
    }
}

/// Inserts `e` into the `n` largest; returns the new count.
fn add_high(a: &mut [Ext; EXT], n: usize, e: Ext) -> usize {
    let p = high_pos(a, n, e.key);
    if p >= EXT {
        return n;
    }
    shift_ext(a, p, n);
    a[p] = e;
    if n < EXT {
        n + 1
    } else {
        n
    }
}

// ---------------------------------------------------------------------------
// Counters of keys (call-path digests, threads)

#[derive(Clone, Copy, Debug)]
pub struct CSlot {
    pub key: u64,
    pub count: u64,
    pub err: u64,
    /// The first hit counted in this slot (for a replaced slot: the hit
    /// that took it).
    pub first: u64,
}

pub const EMPTY_CSLOT: CSlot = CSlot { key: 0, count: 0, err: 0, first: 0 };

/// A Space-Saving counter of `SLOTS` keys.
#[derive(Clone, Copy, Debug)]
pub struct Counter {
    pub slots: [CSlot; SLOTS],
    pub n: usize,
    pub evictions: u64,
    /// Keys counted.
    pub total: u64,
    /// Keys that took a slot: the number of distinct keys while
    /// `evictions` is 0; afterwards an upper bound (a key evicted and seen
    /// again counts twice).
    pub distinct: u64,
}

pub const EMPTY_COUNTER: Counter = Counter { slots: [EMPTY_CSLOT; SLOTS], n: 0, evictions: 0, total: 0, distinct: 0 };

fn find_key(s: &[CSlot; SLOTS], n: usize, k: u64) -> usize {
    let mut i = 0;
    while i < n && i < SLOTS {
        if s[i].key == k {
            return i;
        }
        i += 1;
    }
    n
}

fn min_count(s: &[CSlot; SLOTS], n: usize) -> usize {
    let mut best = 0;
    let mut i = 1;
    while i < n && i < SLOTS {
        if s[i].count < s[best].count {
            best = i;
        }
        i += 1;
    }
    best
}

/// Counts key `k` of hit `seq`.
pub fn count(c: &mut Counter, seq: u64, k: u64) {
    c.total = inc(c.total);
    let n = if c.n <= SLOTS { c.n } else { SLOTS };
    let i = find_key(&c.slots, n, k);
    if i < n {
        c.slots[i].count = inc(c.slots[i].count);
    } else if n < SLOTS {
        c.slots[n] = CSlot { key: k, count: 1, err: 0, first: seq };
        c.n = n + 1;
        c.distinct = inc(c.distinct);
    } else {
        let m = min_count(&c.slots, n);
        let low = c.slots[m].count;
        c.slots[m] = CSlot { key: k, count: inc(low), err: low, first: seq };
        c.evictions = inc(c.evictions);
        c.distinct = inc(c.distinct);
    }
}
