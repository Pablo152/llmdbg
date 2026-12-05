//! Line-table questions: `file:line` -> breakpoint addresses, address ->
//! the covering row, and a function's post-prologue address.
//!
//! All three run a line program (`ldb_line::LineProgram::step`) from start
//! to end, keeping only plain values; none allocates. Output addresses go
//! into a caller-supplied `&mut [u64]`.
//!
//! Sequences whose first address is 0 or a linker tombstone (`u64::MAX`,
//! `u64::MAX - 1`) are ignored: they describe functions the linker
//! discarded (gdb ignores address-0 sequences for the same reason).
//! `DW_LNE_define_file` entries (DWARF 2-4, unused by current compilers)
//! are not matched.

use crate::{line, Error};
use ldb_line::{Entry, LineProgram, Registers};

// ---------------------------------------------------------------------------
// File matching

/// Matching file entries kept per query; more set `FileSet::overflow` and
/// are ignored.
pub const MAX_FILES: usize = 32;

/// The file register values whose entry matches the requested path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSet {
    pub idx: [u64; MAX_FILES],
    pub count: usize,
    pub overflow: bool,
}

pub const NO_FILES: FileSet = FileSet {
    idx: [0; MAX_FILES],
    count: 0,
    overflow: false,
};

fn add_file(fs: FileSet, i: u64) -> FileSet {
    let mut n = fs;
    if fs.count < MAX_FILES {
        n.idx[fs.count] = i;
        n.count = fs.count + 1;
    } else {
        n.overflow = true;
    }
    n
}

/// True if `file` is in the set.
pub fn has_file(fs: FileSet, file: u64) -> bool {
    let mut i: usize = 0;
    while i < fs.count && i < MAX_FILES {
        if fs.idx[i] == file {
            return true;
        }
        i += 1;
    }
    false
}

/// The `file` register value of the file at position `pos` of the table:
/// the position in DWARF 5, one more before.
fn file_number(version: u16, pos: u64) -> u64 {
    if version >= 5 {
        pos
    } else {
        pos.wrapping_add(1)
    }
}

/// The entries of `p`'s file table whose path ends with the components of
/// `path`. `comp_dir` is the unit's `DW_AT_comp_dir` (for DWARF 4 files in
/// directory 0); pass an empty slice if unknown.
pub fn matching_files(p: LineProgram<'_>, path: &[u8], comp_dir: &[u8]) -> Result<FileSet, Error> {
    let h = p.header();
    let mut fs = NO_FILES;
    let mut off = h.files;
    let mut i: u64 = 0;
    while i < h.file_count {
        let (e, next) = line(p.file_entry(off))?;
        let m = entry_matches(p, e, path, comp_dir)?;
        if m {
            fs = add_file(fs, file_number(h.version, i));
        }
        if next <= off {
            return Err(Error::NoProgress);
        }
        off = next;
        i += 1;
    }
    Ok(fs)
}

/// True if the full path of entry `e` ends with the components of `path`.
pub fn entry_matches(
    p: LineProgram<'_>,
    e: Entry,
    path: &[u8],
    comp_dir: &[u8],
) -> Result<bool, Error> {
    let name = match line(p.string(e.path))? {
        Some(s) => s,
        None => return Ok(false),
    };
    let dir = directory_of(p, e)?;
    Ok(path_matches(path, comp_dir, dir, name))
}

/// The directory string of entry `e` (empty for DWARF 4 directory 0, the
/// compilation directory, and for unresolvable strings).
fn directory_of<'a>(p: LineProgram<'a>, e: Entry) -> Result<&'a [u8], Error> {
    match line(p.directory(e.directory_index))? {
        None => Ok(&[]),
        Some(d) => match line(p.string(d.path))? {
            Some(s) => Ok(s),
            None => Ok(&[]),
        },
    }
}

fn is_abs(p: &[u8]) -> bool {
    if p.len() == 0 {
        false
    } else {
        p[0] == b'/'
    }
}

/// Matching state of `piece`.
const P_FAIL: u8 = 0;
const P_MATCH: u8 = 1;
/// The piece matched and the path continues into the piece before it.
const P_NEED: u8 = 2;

/// True if `u[..m]` and `p` agree on their last `min(m, p.len())` bytes.
fn common_tail(u: &[u8], m: usize, p: &[u8]) -> bool {
    let n = p.len();
    let mut k: usize = 0;
    while k < m && k < n && m <= u.len() {
        if u[m - 1 - k] != p[n - 1 - k] {
            return false;
        }
        k += 1;
    }
    true
}

/// Matches the first `m` bytes of the user path `u` against the end of the
/// path piece `p`; `more` says whether pieces come before `p` in the full
/// path. Returns `P_MATCH`, `P_FAIL`, or `P_NEED` with the length of `u`
/// left for the previous piece.
fn piece(u: &[u8], m: usize, p: &[u8], more: bool) -> (u8, usize) {
    if m == 0 || m > u.len() || !common_tail(u, m, p) {
        return (P_FAIL, 0);
    }
    let n = p.len();
    if m <= n {
        return (whole_component(u, m, p, more), 0);
    }
    // The user path is longer: it must continue with a separator.
    if !more || u[m - n - 1] != b'/' {
        return (P_FAIL, 0);
    }
    (P_NEED, m - n - 1)
}

/// `u[..m]` is a suffix of `p` (`m <= p.len()`): a match if it starts a
/// path component, and, for an absolute user path, covers the whole path.
fn whole_component(u: &[u8], m: usize, p: &[u8], more: bool) -> u8 {
    let n = p.len();
    if is_abs(u) {
        if m == n && !more {
            return P_MATCH;
        }
        return P_FAIL;
    }
    if m == n || p[n - m - 1] == b'/' {
        return P_MATCH;
    }
    P_FAIL
}

/// The full path is `name` alone.
const L_NAME: u8 = 0;
/// `dir/name`.
const L_DIR: u8 = 1;
/// `comp_dir/name`.
const L_COMP: u8 = 2;
/// `comp_dir/dir/name`.
const L_ALL: u8 = 3;

fn layout(comp: &[u8], dir: &[u8], name: &[u8]) -> u8 {
    if is_abs(name) {
        return L_NAME;
    }
    if dir.len() == 0 {
        if comp.len() == 0 {
            return L_NAME;
        }
        return L_COMP;
    }
    if is_abs(dir) || comp.len() == 0 {
        return L_DIR;
    }
    L_ALL
}

/// True if the components of the user path `u` are a suffix of the
/// components of the full path made of `comp`, `dir` and `name` (a relative
/// name is in `dir`; a relative `dir` is in `comp`). No normalisation of
/// `.` or `..` components.
pub fn path_matches(u: &[u8], comp: &[u8], dir: &[u8], name: &[u8]) -> bool {
    if u.len() == 0 || name.len() == 0 {
        return false;
    }
    match layout(comp, dir, name) {
        L_NAME => one(u, name),
        L_DIR => two(u, u.len(), dir, name),
        L_COMP => two(u, u.len(), comp, name),
        _ => three(u, comp, dir, name),
    }
}

fn one(u: &[u8], a: &[u8]) -> bool {
    let (st, _m) = piece(u, u.len(), a, false);
    st == P_MATCH
}

/// `u[..m]` against the path `a/b`.
fn two(u: &[u8], m: usize, a: &[u8], b: &[u8]) -> bool {
    let (st, rest) = piece(u, m, b, true);
    if st == P_NEED {
        let (st2, _m2) = piece(u, rest, a, false);
        return st2 == P_MATCH;
    }
    st == P_MATCH
}

fn three(u: &[u8], a: &[u8], b: &[u8], c: &[u8]) -> bool {
    let (st, rest) = piece(u, u.len(), c, true);
    if st == P_NEED {
        return two(u, rest, a, b);
    }
    st == P_MATCH
}

// ---------------------------------------------------------------------------
// Line -> addresses

/// What `line_addresses` found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineAddrs {
    /// Addresses written at the start of the output, sorted, distinct.
    pub count: usize,
    /// More addresses than the output holds.
    pub more: bool,
    /// The line the addresses are for: the requested one if `exact`, else
    /// the next greater line with code (0 if there is none).
    pub line: u64,
    pub exact: bool,
    /// File entries that matched the path, and whether some were dropped
    /// past `MAX_FILES`.
    pub files: usize,
    pub files_overflow: bool,
}

/// True for the first address of a sequence a linker discarded.
fn tombstone(addr: u64) -> bool {
    addr == 0 || addr >= 0xffff_ffff_ffff_fffe
}

/// Per-sequence state of a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Run {
    /// The next row starts a sequence.
    first: bool,
    /// The current sequence is ignored.
    skip: bool,
    /// The previous row was on the line.
    in_run: bool,
    /// The current run's address was taken.
    taken: bool,
}

const SEQ_START: Run = Run {
    first: true,
    skip: false,
    in_run: false,
    taken: false,
};

/// What a pass collected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pass {
    count: usize,
    more: bool,
    best: u64,
    has_best: bool,
}

const NO_PASS: Pass = Pass {
    count: 0,
    more: false,
    best: 0,
    has_best: false,
};

/// True if `a` is among `out[..n]`.
pub fn seen(out: &[u64], n: usize, a: u64) -> bool {
    let mut i: usize = 0;
    while i < n && i < out.len() {
        if out[i] == a {
            return true;
        }
        i += 1;
    }
    false
}

/// Adds `a` to the output unless it is there already.
fn emit(acc: Pass, a: u64, out: &mut [u64]) -> Pass {
    if seen(out, acc.count, a) {
        return acc;
    }
    let mut n = acc;
    if acc.count < out.len() {
        out[acc.count] = a;
        n.count = acc.count + 1;
    } else {
        n.more = true;
    }
    n
}

/// True for a statement row of a matching file with a line after `want`
/// and before the best one so far.
fn better(fs: FileSet, want: u64, row: Registers, acc: Pass) -> bool {
    if !row.is_stmt || row.line <= want {
        return false;
    }
    if acc.has_best && row.line >= acc.best {
        return false;
    }
    has_file(fs, row.file)
}

fn note_best(fs: FileSet, want: u64, row: Registers, skip: bool, acc: Pass) -> Pass {
    if skip || !better(fs, want, row, acc) {
        return acc;
    }
    let mut n = acc;
    n.best = row.line;
    n.has_best = true;
    n
}

fn on_line(fs: FileSet, want: u64, row: Registers) -> bool {
    if row.line != want {
        return false;
    }
    has_file(fs, row.file)
}

fn sequence_skip(st: Run, addr: u64) -> bool {
    if st.first {
        tombstone(addr)
    } else {
        st.skip
    }
}

fn both(a: bool, b: bool) -> bool {
    if a {
        b
    } else {
        false
    }
}

/// Feeds one row to a pass. With `every_row`, every statement row on the
/// line counts, not only the first of each run.
fn on_row(
    fs: FileSet,
    want: u64,
    every_row: bool,
    row: Registers,
    st: Run,
    acc: Pass,
    out: &mut [u64],
) -> (Run, Pass) {
    if row.end_sequence {
        return (SEQ_START, acc);
    }
    let skip = sequence_skip(st, row.address);
    let a = note_best(fs, want, row, skip, acc);
    if !on_line(fs, want, row) {
        return (
            Run {
                first: false,
                skip,
                in_run: false,
                taken: false,
            },
            a,
        );
    }
    let taken = both(both(st.in_run, st.taken), !every_row);
    if taken || !row.is_stmt || skip {
        return (
            Run {
                first: false,
                skip,
                in_run: true,
                taken,
            },
            a,
        );
    }
    let n = emit(a, row.address, out);
    (
        Run {
            first: false,
            skip,
            in_run: true,
            taken: true,
        },
        n,
    )
}

/// One pass over the program for line `want`.
fn pass(
    p: LineProgram<'_>,
    fs: FileSet,
    want: u64,
    every_row: bool,
    out: &mut [u64],
) -> Result<Pass, Error> {
    let mut regs = p.initial_registers();
    let mut off = p.program_offset();
    let end = p.program_end();
    let mut st = SEQ_START;
    let mut acc = NO_PASS;
    while off < end {
        let s = line(p.step(regs, off))?;
        if s.next <= off {
            return Err(Error::NoProgress);
        }
        if let Some(row) = s.row {
            let (st2, acc2) = on_row(fs, want, every_row, row, st, acc, out);
            st = st2;
            acc = acc2;
        }
        regs = s.regs;
        off = s.next;
    }
    Ok(acc)
}

/// Moves `out[i]` left to its place among the sorted `out[..i]`.
fn insert(out: &mut [u64], i: usize) {
    let mut j = i;
    while j > 0 && j < out.len() {
        let a = out[j - 1];
        let b = out[j];
        if a <= b {
            return;
        }
        out[j - 1] = b;
        out[j] = a;
        j -= 1;
    }
}

/// Sorts `out[..n]` (insertion sort: outputs are short).
pub fn sort(out: &mut [u64], n: usize) {
    let mut i: usize = 1;
    while i < n && i < out.len() {
        insert(out, i);
        i += 1;
    }
}

/// The breakpoint addresses for line `want` of the file `path` (matched by
/// whole trailing components, see `path_matches`) in the line program `p`:
/// the first `is_stmt` address of each contiguous run of rows on that line,
/// over every sequence, sorted and distinct. If no row has the line, the
/// addresses of the next greater line with code. `comp_dir` is the unit's
/// `DW_AT_comp_dir` (or empty).
///
/// With `every_row`, the address of every statement row on the line is
/// returned instead (gdb's candidates): a run of rows can span two
/// functions (two lambdas on one line, one function's last row and the
/// next one's first), which only scope information separates; the caller
/// then keeps the first address per innermost scope.
pub fn line_addresses(
    p: LineProgram<'_>,
    path: &[u8],
    comp_dir: &[u8],
    want: u64,
    every_row: bool,
    out: &mut [u64],
) -> Result<LineAddrs, Error> {
    let fs = matching_files(p, path, comp_dir)?;
    if fs.count == 0 {
        return Ok(LineAddrs {
            count: 0,
            more: false,
            line: want,
            exact: false,
            files: 0,
            files_overflow: fs.overflow,
        });
    }
    let first = pass(p, fs, want, every_row, out)?;
    if first.count > 0 || !first.has_best {
        return Ok(finish(out, first, fs, want, first.count > 0));
    }
    let second = pass(p, fs, first.best, every_row, out)?;
    Ok(finish(out, second, fs, first.best, false))
}

fn finish(out: &mut [u64], r: Pass, fs: FileSet, at: u64, exact: bool) -> LineAddrs {
    sort(out, r.count);
    LineAddrs {
        count: r.count,
        more: r.more,
        line: at,
        exact,
        files: fs.count,
        files_overflow: fs.overflow,
    }
}

// ---------------------------------------------------------------------------
// Address -> row

/// The row covering an address, and where its range ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// The row: the last `is_stmt` row at its address if there is one,
    /// else the last row there (as gdb picks).
    pub regs: Registers,
    /// Address of the next row with a greater address (or the end of the
    /// sequence): the row covers `[regs.address, end)`.
    pub end: u64,
}

/// Rows at one address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Group {
    has: bool,
    last: Registers,
    stmt: Registers,
    has_stmt: bool,
}

fn group_of(row: Registers) -> Group {
    Group {
        has: true,
        last: row,
        stmt: row,
        has_stmt: row.is_stmt,
    }
}

fn add_to(g: Group, row: Registers) -> Group {
    let mut n = g;
    n.last = row;
    if row.is_stmt {
        n.stmt = row;
        n.has_stmt = true;
    }
    n
}

fn chosen(g: Group) -> Registers {
    if g.has_stmt {
        g.stmt
    } else {
        g.last
    }
}

/// What a row does to the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Feed {
    Hit(Row),
    Next(Group),
}

fn feed(g: Group, row: Registers, pc: u64, initial: Registers) -> Feed {
    if g.has && g.last.address < row.address && g.last.address <= pc && pc < row.address {
        return Feed::Hit(Row {
            regs: chosen(g),
            end: row.address,
        });
    }
    if row.end_sequence {
        return Feed::Next(Group {
            has: false,
            last: initial,
            stmt: initial,
            has_stmt: false,
        });
    }
    if g.has && g.last.address == row.address {
        return Feed::Next(add_to(g, row));
    }
    Feed::Next(group_of(row))
}

/// The row of `p` covering `pc`: in the first sequence (in program order)
/// whose rows cover it. `None` if no sequence covers `pc`.
pub fn row_at(p: LineProgram<'_>, pc: u64) -> Result<Option<Row>, Error> {
    let init = p.initial_registers();
    let mut regs = init;
    let mut off = p.program_offset();
    let end = p.program_end();
    let mut g = Group {
        has: false,
        last: init,
        stmt: init,
        has_stmt: false,
    };
    while off < end {
        let s = line(p.step(regs, off))?;
        if s.next <= off {
            return Err(Error::NoProgress);
        }
        if let Some(row) = s.row {
            match feed(g, row, pc, init) {
                Feed::Hit(found) => return Ok(Some(found)),
                Feed::Next(n) => g = n,
            }
        }
        regs = s.regs;
        off = s.next;
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Post-prologue address

/// `Prologue::rule`.
/// The first row in the function's range marked `prologue_end`.
pub const RULE_PROLOGUE_END: u8 = 1;
/// The first statement row after the entry with a line other than the
/// entry row's (gdb's approach without `prologue_end`).
pub const RULE_SECOND_LINE: u8 = 2;
/// Neither: the entry address itself.
pub const RULE_ENTRY: u8 = 3;
/// No other line in the range (a function on one line): the first
/// statement row after the entry's (gdb's next line-table row).
pub const RULE_SECOND_ROW: u8 = 4;

/// A function breakpoint address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prologue {
    pub address: u64,
    /// `RULE_*`.
    pub rule: u8,
    /// The line of the row at `address` (0 if no row was found).
    pub line: u64,
}

/// Search state of `after_prologue`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PState {
    /// A row at or before the entry was seen in this sequence.
    has_line0: bool,
    line0: u64,
    cover: u64,
    has_second: bool,
    second: u64,
    second_line: u64,
    /// The first statement row after the entry, any line.
    has_row2: bool,
    row2: u64,
}

const NO_PSTATE: PState = PState {
    has_line0: false,
    line0: 0,
    cover: 0,
    has_second: false,
    second: 0,
    second_line: 0,
    has_row2: false,
    row2: 0,
};

fn decide(ps: PState, entry: u64) -> Prologue {
    if ps.has_second {
        return Prologue {
            address: ps.second,
            rule: RULE_SECOND_LINE,
            line: ps.second_line,
        };
    }
    if ps.has_row2 {
        return Prologue {
            address: ps.row2,
            rule: RULE_SECOND_ROW,
            line: ps.line0,
        };
    }
    Prologue {
        address: entry,
        rule: RULE_ENTRY,
        line: ps.line0,
    }
}

/// The entry row's line: the first row at the greatest address not after
/// the entry.
fn note_cover(ps: PState, row: Registers, entry: u64) -> PState {
    if row.address > entry {
        return ps;
    }
    if ps.has_line0 && row.address <= ps.cover {
        return ps;
    }
    let mut n = ps;
    n.has_line0 = true;
    n.line0 = row.line;
    n.cover = row.address;
    n
}

fn note_second(ps: PState, row: Registers, entry: u64, high: u64) -> PState {
    if !ps.has_line0 || ps.has_second || !row.is_stmt {
        return ps;
    }
    if row.address <= entry || row.address >= high || row.line == 0 {
        return ps;
    }
    let mut n = ps;
    if !ps.has_row2 {
        n.has_row2 = true;
        n.row2 = row.address;
    }
    if row.line == ps.line0 {
        return n;
    }
    n.has_second = true;
    n.second = row.address;
    n.second_line = row.line;
    n
}

/// What a row does to the prologue search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PFeed {
    Done(Prologue),
    Next(PState),
}

fn prologue_row(ps: PState, row: Registers, entry: u64, high: u64) -> PFeed {
    if row.end_sequence {
        // The sequence held the entry only if it ends after it.
        if ps.has_line0 && row.address > entry {
            return PFeed::Done(decide(ps, entry));
        }
        return PFeed::Next(NO_PSTATE);
    }
    if row.prologue_end && entry <= row.address && row.address < high {
        return PFeed::Done(Prologue {
            address: row.address,
            rule: RULE_PROLOGUE_END,
            line: row.line,
        });
    }
    if ps.has_line0 && row.address >= high {
        return PFeed::Done(decide(ps, entry));
    }
    PFeed::Next(note_second(note_cover(ps, row, entry), row, entry, high))
}

/// The breakpoint address of the function whose code starts at `entry` and
/// whose range ends at `high`: the first row in `[entry, high)` marked
/// `prologue_end`; else the first statement row after the entry, before
/// `high`, whose line differs from the entry row's (in the sequence holding
/// the entry); else the first statement row after the entry before `high`
/// (a function written on one line); else `entry`. The program is run from `from`, an offset in
/// its unit where a sequence starts (`p.program_offset()`, or a
/// `LineSeq::start` from the symbol index); the search stops at the end of
/// the sequence holding the entry.
pub fn after_prologue(
    p: LineProgram<'_>,
    from: usize,
    entry: u64,
    high: u64,
) -> Result<Prologue, Error> {
    let start = if from < p.program_offset() {
        p.program_offset()
    } else {
        from
    };
    prologue_loop(p, start, entry, high)
}

fn prologue_loop(
    p: LineProgram<'_>,
    start: usize,
    entry: u64,
    high: u64,
) -> Result<Prologue, Error> {
    let mut regs = p.initial_registers();
    let mut off = start;
    let end = p.program_end();
    let mut ps = NO_PSTATE;
    while off < end {
        let s = line(p.step(regs, off))?;
        if s.next <= off {
            return Err(Error::NoProgress);
        }
        if let Some(row) = s.row {
            match prologue_row(ps, row, entry, high) {
                PFeed::Done(r) => return Ok(r),
                PFeed::Next(n) => ps = n,
            }
        }
        regs = s.regs;
        off = s.next;
    }
    Ok(decide(ps, entry))
}
