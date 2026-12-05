//! The scope cursor: the scopes containing a pc and their variables, one
//! record per call.
//!
//! Phases. `START` reads the given function (or the unit root). `DESCEND`
//! walks children looking for a scope (subprogram, inlined subroutine,
//! lexical/try/catch block) whose ranges contain the pc, pushing each one
//! found on the caller's path stack and continuing in its children; a
//! nested subprogram containing the pc restarts the path (it is its own
//! frame). Then, for each path entry from the innermost: `SCOPE` emits the
//! scope record, `VARS` walks its children for variables, `ORIGIN` and
//! `INHERIT` walk the children of its abstract origin for variables no
//! concrete child refers to.
//!
//! The descent. Lexical blocks without address attributes are entered as
//! part of the scope around them (gdb does the same). Until a function is
//! found (a search from the unit root), every subprogram, block, inlined
//! call, namespace and structure/class/union type is entered, since
//! functions nest in all of them (GCC puts a C++ lambda's `operator()` in
//! its closure type, inside the function that defines the lambda). An
//! inlined call that holds the pc only through an empty range at its entry
//! pc (`attrs::scope_hit`) is taken only if no sibling's ranges contain the
//! pc (the `fallback` field).
//!
//! State. `ScopeState` is a plain struct (the phase, the next DIE offset,
//! the transparent-container nesting `level` of the current walk, the path
//! depth, the entry being emitted, the fallback); the path stack is the
//! caller's. Within a phase every step strictly advances `next`, except
//! that pushing a fallback goes back to an earlier sibling's children (and
//! deepens the path); `next_item` also carries an explicit fuel bound, since
//! `next` restarts at each scope. Running out of fuel is
//! `Error::NoProgress` (not reached on compiler output; possible only for
//! absurdly deep nests of functions in hostile input).

use crate::attrs::{
    at_entry, collect, die_ref, frame_base_at, has_decl, is_tls, local_origin, past, pc_hit,
    resolve, scope_hit, variable_location, Attrs, PcHit,
};
use crate::*;
use ldb_dwarf::consts::*;
use ldb_dwarf::Die;
use ldb_symbols::attrs::name_ref;
use ldb_symbols::REF_UNIT;

/// One scope on the path from the function to the pc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathEntry {
    /// Section offset of the scope's DIE.
    pub die: usize,
    /// `SCOPE_*`.
    pub kind: u8,
    /// Offset of its first child; 0 if it has none.
    pub children: usize,
    /// The range containing the pc, and the entry pc.
    pub low: u64,
    pub high: u64,
    pub entry: u64,
    /// Its abstract origin if that lies in the unit; 0 otherwise.
    pub origin: usize,
}

/// A filler value for path stacks.
pub const EMPTY_ENTRY: PathEntry = PathEntry {
    die: 0,
    kind: 0,
    children: 0,
    low: 0,
    high: 0,
    entry: 0,
    origin: 0,
};

/// Phases of the cursor.
pub const PH_START: u8 = 0;
pub const PH_DESCEND: u8 = 1;
pub const PH_SCOPE: u8 = 2;
pub const PH_VARS: u8 = 3;
pub const PH_ORIGIN: u8 = 4;
pub const PH_INHERIT: u8 = 5;
pub const PH_END: u8 = 6;

/// Where a scope walk is. Plain data; the caller keeps it between calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScopeState {
    pub phase: u8,
    pub pc: u64,
    /// The function DIE the walk started from; 0 for the unit root.
    pub start: usize,
    /// Section offset of the next DIE to read.
    pub next: usize,
    /// Transparent containers entered by the current walk (lexical blocks
    /// without addresses; namespaces when searching from the root).
    pub level: usize,
    /// Entries in use on the path stack.
    pub depth: usize,
    /// The path entry being emitted (from `depth - 1` down to 0).
    pub cur: usize,
    /// During the descent: the first inlined call among the current
    /// children that holds the pc only through an empty range at its entry
    /// (see `attrs::scope_hit`); used if no sibling contains the pc. 0 if
    /// none.
    pub fallback: usize,
}

/// A walk for `pc` (a file address) starting at the subprogram DIE at
/// section offset `function` (from the symbol index), or at the unit root
/// when `function` is 0.
pub fn start(pc: u64, function: usize) -> ScopeState {
    ScopeState {
        phase: PH_START,
        pc,
        start: function,
        next: 0,
        level: 0,
        depth: 0,
        cur: 0,
        fallback: 0,
    }
}

/// True once `next_item` has nothing more to give.
pub fn finished(st: ScopeState) -> bool {
    st.phase == PH_END
}

/// Result of one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Out {
    Emit(Item),
    Skip,
}

/// The next record and the state after it, or `None` at the end.
pub fn next_item(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
) -> Result<Option<(Item, ScopeState)>, Error> {
    let fuel = fuel_for(r, path.len());
    next_loop(r, st, path, fuel)
}

/// A bound on the steps without a record: the descent advances through the
/// unit once; each scope is one step plus two walks (its children, its
/// origin's children) that each advance through the unit.
fn fuel_for(r: Resolver<'_>, path_len: usize) -> u64 {
    let dies = (r.unit.data.len() as u64).checked_add(4);
    let scopes = (path_len as u64).checked_mul(2);
    match (dies, scopes) {
        (Some(d), Some(s)) => match s.checked_add(4) {
            Some(s4) => d.checked_mul(s4).unwrap_or(u64::MAX),
            None => u64::MAX,
        },
        _ => u64::MAX,
    }
}

fn next_loop(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
    fuel: u64,
) -> Result<Option<(Item, ScopeState)>, Error> {
    let mut s = st;
    let mut left = fuel;
    while left > 0 {
        if s.phase == PH_END {
            return Ok(None);
        }
        let (o, n) = step(r, s, path)?;
        match o {
            Out::Emit(item) => return Ok(Some((item, n))),
            Out::Skip => s = n,
        }
        left -= 1;
    }
    Err(Error::NoProgress)
}

/// What `fill` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filled {
    /// Records written at the start of the buffer.
    pub count: usize,
    /// The state to resume from.
    pub state: ScopeState,
    /// True if there are no more records.
    pub finished: bool,
}

/// Writes records into `out` until it is full or the walk ends.
pub fn fill(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
    out: &mut [Item],
) -> Result<Filled, Error> {
    let mut s = st;
    let mut i: usize = 0;
    while i < out.len() {
        match next_item(r, s, path)? {
            None => {
                return Ok(Filled {
                    count: i,
                    state: s,
                    finished: true,
                })
            }
            Some((item, n)) => {
                out[i] = item;
                s = n;
                i += 1;
            }
        }
    }
    Ok(Filled {
        count: i,
        state: s,
        finished: false,
    })
}

fn step(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
) -> Result<(Out, ScopeState), Error> {
    match st.phase {
        PH_START => start_step(r, st, path),
        PH_DESCEND => descend_step(r, st, path),
        PH_SCOPE => scope_step(r, st, path),
        PH_VARS => vars_step(r, st, path),
        PH_ORIGIN => origin_step(r, st, path),
        PH_INHERIT => inherit_step(r, st, path),
        _ => Ok((Out::Skip, ended(st))),
    }
}

fn ended(st: ScopeState) -> ScopeState {
    let mut s = st;
    s.phase = PH_END;
    s
}

// ---------------------------------------------------------------------------
// Classification

const C_OTHER: u8 = 0;
const C_FUNCTION: u8 = 1;
const C_INLINED: u8 = 2;
const C_BLOCK: u8 = 3;
const C_NAMESPACE: u8 = 4;
const C_VARIABLE: u8 = 5;

fn class_of(tag: u64) -> u8 {
    match tag {
        DW_TAG_subprogram => C_FUNCTION,
        DW_TAG_inlined_subroutine => C_INLINED,
        DW_TAG_lexical_block | DW_TAG_try_block | DW_TAG_catch_block => C_BLOCK,
        DW_TAG_namespace
        | DW_TAG_module
        | DW_TAG_structure_type
        | DW_TAG_class_type
        | DW_TAG_union_type
        | DW_TAG_interface_type => C_NAMESPACE,
        DW_TAG_variable | DW_TAG_formal_parameter | DW_TAG_unspecified_parameters => C_VARIABLE,
        _ => C_OTHER,
    }
}

fn scope_kind(class: u8) -> u8 {
    match class {
        C_FUNCTION => SCOPE_FUNCTION,
        C_INLINED => SCOPE_INLINED,
        _ => SCOPE_BLOCK,
    }
}

/// Saturating `level + 1` (the level never exceeds the bytes read).
fn deeper(level: usize) -> usize {
    level.checked_add(1).unwrap_or(usize::MAX)
}

/// Moves past `d` and its subtree.
fn skip_die(r: Resolver<'_>, st: ScopeState, d: Die) -> Result<(Out, ScopeState), Error> {
    let mut s = st;
    if d.has_children {
        s.next = r.unit.sibling(d)?;
        return Ok((Out::Skip, s));
    }
    s.next = r.unit.attrs_end(d)?;
    Ok((Out::Skip, s))
}

/// Enters `d`'s children as part of the current walk (a transparent
/// container whose attributes end at `end`).
fn enter(st: ScopeState, d: Die, end: usize) -> ScopeState {
    let mut s = st;
    s.next = end;
    if d.has_children {
        s.level = deeper(st.level);
    }
    s
}

/// After a null entry ending a transparent container, or (`level == 0`)
/// the walk.
fn leave(st: ScopeState, d: Die) -> ScopeState {
    let mut s = st;
    s.next = d.attrs_off;
    if s.level > 0 {
        s.level -= 1;
    }
    s
}

// ---------------------------------------------------------------------------
// Start and descent

fn start_step(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
) -> Result<(Out, ScopeState), Error> {
    if st.start == 0 {
        return root_start(r, st);
    }
    let d = r.unit.die_at(st.start)?;
    if d.tag != DW_TAG_subprogram {
        return Err(Error::BadStart);
    }
    let (a, end) = collect(r.unit, d)?;
    let h = pc_hit(r, a, st.pc)?;
    if !h.contains {
        return Err(Error::NotInScope);
    }
    push(r, st, path, d, a, end, h)
}

fn root_start(r: Resolver<'_>, st: ScopeState) -> Result<(Out, ScopeState), Error> {
    let root = r.unit.root()?;
    if !root.has_children {
        return Ok((Out::Skip, ended(st)));
    }
    let mut s = st;
    s.next = r.unit.attrs_end(root)?;
    s.level = 0;
    s.depth = 0;
    s.phase = PH_DESCEND;
    Ok((Out::Skip, s))
}

/// Puts the scope `d` (attributes `a` ending at `end`, ranges `h`) on the
/// path and continues in its children. A function starts a new path.
fn push(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
    d: Die,
    a: Attrs,
    end: usize,
    h: PcHit,
) -> Result<(Out, ScopeState), Error> {
    let class = class_of(d.tag);
    let mut s = st;
    if class == C_FUNCTION {
        s.depth = 0;
    }
    if s.depth >= path.len() {
        return Err(Error::TooDeep);
    }
    path[s.depth] = PathEntry {
        die: d.offset,
        kind: scope_kind(class),
        children: if d.has_children { end } else { 0 },
        low: h.low,
        high: h.high,
        entry: h.entry,
        origin: local_origin(r, a),
    };
    s.depth += 1;
    s.next = end;
    s.level = 0;
    s.fallback = 0;
    if d.has_children {
        s.phase = PH_DESCEND;
        return Ok((Out::Skip, s));
    }
    Ok((Out::Skip, descended(s)))
}

/// The descent is over: emit from the innermost scope.
fn descended(st: ScopeState) -> ScopeState {
    let mut s = st;
    if st.depth == 0 {
        s.phase = PH_END;
        return s;
    }
    s.phase = PH_SCOPE;
    s.cur = st.depth - 1;
    s
}

fn descend_step(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
) -> Result<(Out, ScopeState), Error> {
    if st.next >= r.unit.data.len() {
        return Ok((Out::Skip, descended(st)));
    }
    let d = r.unit.die_at(st.next)?;
    if d.is_null() {
        if st.level > 0 {
            return Ok((Out::Skip, leave(st, d)));
        }
        if st.fallback > 0 {
            return push_fallback(r, st, path);
        }
        return Ok((Out::Skip, descended(st)));
    }
    match class_of(d.tag) {
        C_FUNCTION => candidate(r, st, path, d),
        C_INLINED | C_BLOCK => nested_candidate(r, st, path, d),
        C_NAMESPACE => namespace_step(r, st, d),
        _ => skip_die(r, st, d),
    }
}

/// Enters `d`'s children as part of the current walk.
fn enter_die(r: Resolver<'_>, st: ScopeState, d: Die) -> Result<(Out, ScopeState), Error> {
    let end = r.unit.attrs_end(d)?;
    Ok((Out::Skip, enter(st, d, end)))
}

/// Inlined calls and blocks are scopes inside a function. Before a
/// function is found (searching from the unit root) they are entered:
/// they may hold nested functions (GCC puts a C++ lambda's `operator()`
/// inside the function that defines it).
fn nested_candidate(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
    d: Die,
) -> Result<(Out, ScopeState), Error> {
    if st.depth == 0 {
        return enter_die(r, st, d);
    }
    candidate(r, st, path, d)
}

/// No sibling contained the pc: push the inlined call that holds it at its
/// entry through an empty range.
fn push_fallback(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
) -> Result<(Out, ScopeState), Error> {
    let d = r.unit.die_at(st.fallback)?;
    if d.is_null() {
        return Err(Error::BadState);
    }
    let (a, end) = collect(r.unit, d)?;
    let h = scope_hit(r, d.tag, a, st.pc)?;
    if !h.contains {
        return Err(Error::BadState);
    }
    push(r, st, path, d, a, end, h)
}

/// Namespaces and types are searched for functions only from the unit
/// root (GCC puts a C++ lambda's `operator()` in its closure type, inside
/// the function that defines the lambda).
fn namespace_step(r: Resolver<'_>, st: ScopeState, d: Die) -> Result<(Out, ScopeState), Error> {
    if st.depth > 0 {
        return skip_die(r, st, d);
    }
    enter_die(r, st, d)
}

/// A scope DIE: pushed if it contains the pc; entered if it is a block
/// without addresses, or if no function has been found yet (nested
/// functions); else skipped.
fn candidate(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
    d: Die,
) -> Result<(Out, ScopeState), Error> {
    let (a, end) = collect(r.unit, d)?;
    let h = pc_hit(r, a, st.pc)?;
    if h.contains {
        return push(r, st, path, d, a, end, h);
    }
    let e = at_entry(h, d.tag, st.pc);
    if e.contains {
        return Ok((Out::Skip, with_fallback(r, st, d, a, end)?));
    }
    if st.depth == 0 {
        return Ok((Out::Skip, enter(st, d, end)));
    }
    if h.has_pc || d.tag == DW_TAG_subprogram || d.tag == DW_TAG_inlined_subroutine {
        return skip_attrs_known(r, st, d, a, end);
    }
    Ok((Out::Skip, enter(st, d, end)))
}

/// Remembers `d` as the fallback (if it is the first) and moves past it.
fn with_fallback(
    r: Resolver<'_>,
    st: ScopeState,
    d: Die,
    a: Attrs,
    end: usize,
) -> Result<ScopeState, Error> {
    let mut s = st;
    if st.fallback == 0 {
        s.fallback = d.offset;
    }
    s.next = past(r, d, a, end)?;
    Ok(s)
}

/// Moves past `d` (attributes `a` ending at `end`) and its subtree.
fn skip_attrs_known(
    r: Resolver<'_>,
    st: ScopeState,
    d: Die,
    a: Attrs,
    end: usize,
) -> Result<(Out, ScopeState), Error> {
    let mut s = st;
    s.next = past(r, d, a, end)?;
    Ok((Out::Skip, s))
}

// ---------------------------------------------------------------------------
// Emission

/// Path entry `i`, which must be in use.
fn entry_at(st: ScopeState, path: &[PathEntry], i: usize) -> Result<PathEntry, Error> {
    if i >= st.depth || i >= path.len() {
        return Err(Error::BadState);
    }
    Ok(path[i])
}

fn scope_step(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
) -> Result<(Out, ScopeState), Error> {
    let e = entry_at(st, path, st.cur)?;
    let f = entry_at(st, path, 0)?;
    let d = r.unit.die_at(e.die)?;
    if d.is_null() {
        return Err(Error::BadState);
    }
    let (a, _end) = collect(r.unit, d)?;
    let item = make_scope(r, st, e, f, a)?;
    let mut s = st;
    s.phase = PH_VARS;
    s.next = e.children;
    s.level = 0;
    Ok((Out::Emit(Item::Scope(item)), s))
}

fn make_scope(
    r: Resolver<'_>,
    st: ScopeState,
    e: PathEntry,
    f: PathEntry,
    a: Attrs,
) -> Result<Scope, Error> {
    let (m, pending) = resolve(r, a)?;
    let fb = scope_frame_base(r, e, m, st.pc)?;
    Ok(Scope {
        kind: e.kind,
        depth: st.cur as u32,
        die: e.die as u64,
        frame: f.die as u64,
        origin: die_ref(r, a.base.has_origin, a.base.origin),
        name: index(name_ref(r, m.base.has_name, m.base.name))?,
        linkage: index(name_ref(r, m.base.has_linkage, m.base.linkage))?,
        decl_file: m.base.decl_file,
        decl_line: m.base.decl_line,
        call_file: a.base.call_file,
        call_line: a.base.call_line,
        call_column: a.base.call_column,
        low: e.low,
        high: e.high,
        entry: e.entry,
        frame_base: fb,
        pending,
    })
}

fn scope_frame_base(r: Resolver<'_>, e: PathEntry, m: Attrs, pc: u64) -> Result<Loc, Error> {
    if e.kind == SCOPE_FUNCTION {
        return frame_base_at(r, m, pc);
    }
    Ok(Loc::OptimizedOut)
}

/// The scope's own variables are done: look at its abstract origin.
fn to_origin(st: ScopeState) -> ScopeState {
    let mut s = st;
    s.phase = PH_ORIGIN;
    s.level = 0;
    s
}

fn vars_step(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
) -> Result<(Out, ScopeState), Error> {
    if st.next == 0 || st.next >= r.unit.data.len() {
        return Ok((Out::Skip, to_origin(st)));
    }
    let d = r.unit.die_at(st.next)?;
    if d.is_null() {
        if st.level == 0 {
            return Ok((Out::Skip, to_origin(st)));
        }
        return Ok((Out::Skip, leave(st, d)));
    }
    match class_of(d.tag) {
        C_VARIABLE => emit_var(r, st, path, d, false),
        C_BLOCK => block_in_vars(r, st, d),
        _ => skip_die(r, st, d),
    }
}

/// A block inside a scope: transparent if it has no addresses (its
/// variables belong to the scope), else skipped (it is either the next
/// scope inward, already emitted, or does not contain the pc).
fn block_in_vars(r: Resolver<'_>, st: ScopeState, d: Die) -> Result<(Out, ScopeState), Error> {
    let (a, end) = collect(r.unit, d)?;
    if a.base.has_low || a.base.has_ranges {
        return skip_attrs_known(r, st, d, a, end);
    }
    Ok((Out::Skip, enter(st, d, end)))
}

fn emit_var(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
    d: Die,
    inherited: bool,
) -> Result<(Out, ScopeState), Error> {
    let e = entry_at(st, path, st.cur)?;
    let (a, end) = collect(r.unit, d)?;
    let v = make_var(r, st, e, d, a, inherited)?;
    let mut s = st;
    s.next = past(r, d, a, end)?;
    Ok((Out::Emit(Item::Var(v)), s))
}

fn var_kind(tag: u64, loc: Loc, tls: bool) -> u8 {
    if tag == DW_TAG_formal_parameter {
        return VAR_PARAMETER;
    }
    if tag == DW_TAG_unspecified_parameters {
        return VAR_UNSPECIFIED;
    }
    if tls {
        return VAR_STATIC;
    }
    match loc {
        Loc::Address(_) => VAR_STATIC,
        _ => VAR_LOCAL,
    }
}

fn var_flags(a: Attrs, m: Attrs, inherited: bool, tls: bool) -> u32 {
    let mut f: u32 = 0;
    if m.artificial {
        f |= VF_ARTIFICIAL;
    }
    if m.base.external {
        f |= VF_EXTERNAL;
    }
    if a.base.declaration {
        f |= VF_DECLARATION;
    }
    if inherited {
        f |= VF_INHERITED;
    }
    if has_decl(m) {
        f |= VF_HAS_DECL;
    }
    if tls {
        f |= VF_TLS;
    }
    f
}

fn make_var(
    r: Resolver<'_>,
    st: ScopeState,
    e: PathEntry,
    d: Die,
    a: Attrs,
    inherited: bool,
) -> Result<Var, Error> {
    let (m, pending) = resolve(r, a)?;
    let loc = variable_location(r, m, st.pc)?;
    let tls = is_tls(r, m.base.has_location, m.base.location)?;
    Ok(Var {
        kind: var_kind(d.tag, loc, tls),
        flags: var_flags(a, m, inherited, tls),
        depth: st.cur as u32,
        scope: e.die as u64,
        die: d.offset as u64,
        name: index(name_ref(r, m.base.has_name, m.base.name))?,
        ty: die_ref(r, m.has_type, m.ty),
        decl_file: m.base.decl_file,
        decl_line: m.base.decl_line,
        loc,
        pending,
    })
}

// ---------------------------------------------------------------------------
// Abstract instance

/// The scope is done: the next one outward, or the end.
fn scope_done(st: ScopeState) -> ScopeState {
    let mut s = st;
    if st.cur == 0 {
        s.phase = PH_END;
        return s;
    }
    s.cur = st.cur - 1;
    s.phase = PH_SCOPE;
    s
}

/// Starts the walk over the abstract origin's children, if the scope has a
/// local abstract origin with children.
fn origin_step(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
) -> Result<(Out, ScopeState), Error> {
    let e = entry_at(st, path, st.cur)?;
    if e.origin == 0 {
        return Ok((Out::Skip, scope_done(st)));
    }
    let o = r.unit.die_at(e.origin)?;
    if !o.has_children {
        return Ok((Out::Skip, scope_done(st)));
    }
    let mut s = st;
    s.next = r.unit.attrs_end(o)?;
    s.level = 0;
    s.phase = PH_INHERIT;
    Ok((Out::Skip, s))
}

fn inherit_step(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
) -> Result<(Out, ScopeState), Error> {
    if st.next >= r.unit.data.len() {
        return Ok((Out::Skip, scope_done(st)));
    }
    let d = r.unit.die_at(st.next)?;
    if d.is_null() {
        if st.level == 0 {
            return Ok((Out::Skip, scope_done(st)));
        }
        return Ok((Out::Skip, leave(st, d)));
    }
    match class_of(d.tag) {
        C_VARIABLE => inherit_var(r, st, path, d),
        C_BLOCK => inherit_block(r, st, path, d),
        _ => skip_die(r, st, d),
    }
}

/// True if `d`, a direct child of the abstract origin (level 0), is the
/// abstract origin of a direct child of the concrete scope. Children of
/// unreferenced abstract blocks (level > 0) are never referenced.
fn is_referenced(
    r: Resolver<'_>,
    st: ScopeState,
    path: &[PathEntry],
    d: Die,
) -> Result<bool, Error> {
    if st.level > 0 {
        return Ok(false);
    }
    let e = entry_at(st, path, st.cur)?;
    if e.children == 0 {
        return Ok(false);
    }
    referenced(r, e.children, d.offset as u64)
}

/// True if a sibling from `first` on has `DW_AT_abstract_origin` pointing
/// at section offset `target`.
fn referenced(r: Resolver<'_>, first: usize, target: u64) -> Result<bool, Error> {
    let mut off = first;
    // `sibling` returns an offset strictly past the entry it is given.
    while off < r.unit.data.len() {
        let d = r.unit.die_at(off)?;
        if d.is_null() {
            return Ok(false);
        }
        let o = origin_of(r, d)?;
        if o == target {
            return Ok(true);
        }
        let n = r.unit.sibling(d)?;
        if n <= off {
            return Err(Error::NoProgress);
        }
        off = n;
    }
    Ok(false)
}

/// The section offset `d`'s abstract origin points at inside the unit, or
/// `u64::MAX` if it has none there.
fn origin_of(r: Resolver<'_>, d: Die) -> Result<u64, Error> {
    match r.unit.attr(d, DW_AT_abstract_origin)? {
        None => Ok(u64::MAX),
        Some(at) => Ok(local_ref(r, at.value)),
    }
}

fn local_ref(r: Resolver<'_>, v: ldb_dwarf::AttrValue) -> u64 {
    let x = die_ref(r, true, v);
    if x.kind == REF_UNIT {
        x.offset
    } else {
        u64::MAX
    }
}

fn inherit_var(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
    d: Die,
) -> Result<(Out, ScopeState), Error> {
    let seen = is_referenced(r, st, path, d)?;
    if seen {
        return skip_die(r, st, d);
    }
    emit_var(r, st, path, d, true)
}

/// An abstract block: if a concrete block refers to it, it was handled
/// there (or does not contain the pc); otherwise its variables belong to
/// the scope (gdb reads an unreferenced abstract block as transparent).
fn inherit_block(
    r: Resolver<'_>,
    st: ScopeState,
    path: &mut [PathEntry],
    d: Die,
) -> Result<(Out, ScopeState), Error> {
    let seen = is_referenced(r, st, path, d)?;
    if seen {
        return skip_die(r, st, d);
    }
    let end = r.unit.attrs_end(d)?;
    Ok((Out::Skip, enter(st, d, end)))
}
