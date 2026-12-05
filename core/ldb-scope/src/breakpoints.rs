//! `file:line` breakpoints as gdb sets them: `lines::line_addresses` with
//! every statement row, filtered with scope information.
//!
//! For each candidate address, in address order (gdb's linespec):
//! 1. keep only the first address per innermost scope (lexical block,
//!    inlined call or function): a line split over several rows of one
//!    scope gets one breakpoint, a line inlined in several places one per
//!    copy;
//! 2. for a line without code (the next line with code was used), drop an
//!    address that is the entry of the function or inlined call it is in
//!    when that one's line (`DW_AT_decl_line`, or `DW_AT_call_line` for an
//!    inlined call) is after the requested line: the line was between
//!    functions;
//! 3. move an address at or before the post-prologue address of its
//!    out-of-line function there (`lines::after_prologue`), unless
//!    `entry_only` (gdb keeps the entry for GCC units with location lists).

use crate::attrs::{attrs_at, resolve};
use crate::lines::{after_prologue, line_addresses};
use crate::scope::{self, PathEntry};
use crate::*;
use ldb_line::LineProgram;

/// What `line_breakpoints` found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Breakpoints {
    /// Addresses written at the start of the output, sorted, distinct.
    pub count: usize,
    /// The candidates did not all fit in the output (the result is then
    /// computed from those that did).
    pub more: bool,
    /// The line the addresses are for (see `lines::LineAddrs`).
    pub line: u64,
    pub exact: bool,
}

/// The breakpoint addresses for line `want` of `path` in the unit of `r`,
/// whose line program is `p` (see the module documentation). `stack` is the
/// scope walk's path stack; `scratch` must be as long as `out` (it holds
/// the scopes seen). `comp_dir` is the unit's `DW_AT_comp_dir`.
#[allow(clippy::too_many_arguments)]
pub fn line_breakpoints(
    r: Resolver<'_>,
    p: LineProgram<'_>,
    path: &[u8],
    comp_dir: &[u8],
    want: u64,
    entry_only: bool,
    stack: &mut [PathEntry],
    out: &mut [u64],
    scratch: &mut [u64],
) -> Result<Breakpoints, Error> {
    let got = line_addresses(p, path, comp_dir, want, true, out)?;
    let n = refine(
        r, p, got.exact, want, entry_only, stack, out, scratch, got.count,
    )?;
    lines::sort(out, n);
    Ok(Breakpoints {
        count: n,
        more: got.more,
        line: got.line,
        exact: got.exact,
    })
}

/// Progress of `refine`: addresses kept so far, scopes seen so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Kept {
    kept: usize,
    seen: usize,
}

/// Filters the candidates `out[..n]` in place.
#[allow(clippy::too_many_arguments)]
fn refine(
    r: Resolver<'_>,
    p: LineProgram<'_>,
    exact: bool,
    want: u64,
    entry_only: bool,
    stack: &mut [PathEntry],
    out: &mut [u64],
    scratch: &mut [u64],
    n: usize,
) -> Result<usize, Error> {
    let mut k = Kept { kept: 0, seen: 0 };
    let mut i: usize = 0;
    while i < n && i < out.len() {
        let a = out[i];
        k = candidate(r, p, exact, want, entry_only, stack, out, scratch, k, a)?;
        i += 1;
    }
    Ok(k.kept)
}

/// Keeps `addr` (or its post-prologue address) at `out[k.kept]` if it
/// passes the filters. `k.kept` never exceeds the index of the candidate
/// being read, so the compaction is in place.
#[allow(clippy::too_many_arguments)]
fn candidate(
    r: Resolver<'_>,
    p: LineProgram<'_>,
    exact: bool,
    want: u64,
    entry_only: bool,
    stack: &mut [PathEntry],
    out: &mut [u64],
    scratch: &mut [u64],
    k: Kept,
    addr: u64,
) -> Result<Kept, Error> {
    let st = match scope::next_item(r, scope::start(addr, 0), stack)? {
        None => return Ok(keep(out, k, addr)),
        Some((_item, st)) => st,
    };
    let inner = innermost(st, stack)?;
    if lines::seen(scratch, k.seen, inner.die as u64) {
        return Ok(k);
    }
    let k2 = note_scope(scratch, k, inner.die as u64);
    let before = before_function(r, st, stack, exact, want, addr)?;
    if before {
        return Ok(k2);
    }
    let at = adjusted(p, st, stack, entry_only, addr)?;
    Ok(keep(out, k2, at))
}

/// The scope walk's path entry `i`.
fn path_at(st: scope::ScopeState, stack: &[PathEntry], i: usize) -> Result<PathEntry, Error> {
    if i >= st.depth || i >= stack.len() {
        return Err(Error::BadState);
    }
    Ok(stack[i])
}

/// The innermost scope of a walk that has emitted its first record.
fn innermost(st: scope::ScopeState, stack: &[PathEntry]) -> Result<PathEntry, Error> {
    if st.depth == 0 {
        return Err(Error::BadState);
    }
    path_at(st, stack, st.depth - 1)
}

fn note_scope(scratch: &mut [u64], k: Kept, die: u64) -> Kept {
    let mut n = k;
    if k.seen < scratch.len() {
        scratch[k.seen] = die;
        n.seen = k.seen + 1;
    }
    n
}

fn keep(out: &mut [u64], k: Kept, addr: u64) -> Kept {
    if lines::seen(out, k.kept, addr) || k.kept >= out.len() {
        return k;
    }
    out[k.kept] = addr;
    let mut n = k;
    n.kept = k.kept + 1;
    n
}

/// The innermost function or inlined call of the path (its frame 0).
fn frame0(st: scope::ScopeState, stack: &[PathEntry]) -> Result<PathEntry, Error> {
    let mut i = st.depth;
    while i > 0 && i <= stack.len() {
        let e = stack[i - 1];
        if e.kind != SCOPE_BLOCK {
            return Ok(e);
        }
        i -= 1;
    }
    Err(Error::BadState)
}

/// Rule 2: a non-exact line's address at the entry of a function or
/// inlined call that starts after the requested line.
fn before_function(
    r: Resolver<'_>,
    st: scope::ScopeState,
    stack: &[PathEntry],
    exact: bool,
    want: u64,
    addr: u64,
) -> Result<bool, Error> {
    if exact {
        return Ok(false);
    }
    let f = frame0(st, stack)?;
    if f.entry != addr {
        return Ok(false);
    }
    let line = scope_line(r, f)?;
    Ok(want < line)
}

/// A function's `DW_AT_decl_line` (through its chain), or an inlined
/// call's `DW_AT_call_line`.
fn scope_line(r: Resolver<'_>, f: PathEntry) -> Result<u64, Error> {
    let a = attrs_at(r, f.die as u64)?;
    if f.kind == SCOPE_INLINED {
        return Ok(a.base.call_line);
    }
    let (m, _pending) = resolve(r, a)?;
    Ok(m.base.decl_line)
}

/// Rule 3: the post-prologue address of the out-of-line function if `addr`
/// is not past it.
fn adjusted(
    p: LineProgram<'_>,
    st: scope::ScopeState,
    stack: &[PathEntry],
    entry_only: bool,
    addr: u64,
) -> Result<u64, Error> {
    let f = path_at(st, stack, 0)?;
    if entry_only || f.kind != SCOPE_FUNCTION {
        return Ok(addr);
    }
    let pe = after_prologue(p, p.program_offset(), f.entry, range_end(f))?;
    if addr <= pe.address {
        return Ok(pe.address);
    }
    Ok(addr)
}

/// The end of the function's range that holds its entry, if known (the
/// path holds the range containing the pc).
fn range_end(f: PathEntry) -> u64 {
    if f.low <= f.entry && f.entry < f.high {
        f.high
    } else {
        u64::MAX
    }
}
