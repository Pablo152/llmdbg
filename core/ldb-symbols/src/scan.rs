//! The per-unit scan: walks one unit's DIE tree and yields index records,
//! one per call.
//!
//! Emission design. `next_record` returns one record and the `ScanState` to
//! resume from; `fill` repeats it into a caller-supplied `&mut [Record]`
//! and returns when the buffer is full or the unit is done. The scan keeps
//! no state proportional to the unit: `ScanState` is a fixed plain struct
//! (the next DIE offset, the open range list, ...), and the only other
//! memory is the caller's `&mut [Frame]` stack, one frame per open DIE whose
//! children are walked (the tree depth, not the size). A unit deeper than
//! the stack gives `Error::TooDeep`; the caller can retry with a larger one.
//! One record per call (rather than writing a batch inside the walk) keeps
//! every function to one loop, lets the caller stop anywhere, and makes the
//! batch form a trivial loop around it.
//!
//! Order of records for one unit: `UnitInfo`; `TypeSig` for a type unit;
//! the unit's own ranges (`UnitRange`, from `low_pc`/`high_pc` or
//! `DW_AT_ranges` of the root); then, in DIE order, each `Entity` or
//! `Inline` followed by its `CodeRange`s. A skeleton unit (split DWARF)
//! gives `UnitInfo` with `UF_NEEDS_DWO` and its ranges, and nothing else.
//!
//! What is walked. Children are visited only under the unit root,
//! namespaces and modules, structure/class/union/interface types,
//! subprograms, inlined subroutines and lexical blocks; any other subtree is
//! skipped with `DW_AT_sibling` when present. Variables inside functions
//! are emitted only when they have a static address (function-local
//! statics); others are skipped after reading their attributes. Data
//! members are read only to find static member declarations (DWARF 4).

use crate::attrs::{
    collect, list_context, list_section, name_ref, pc_range, range_list, reference, skip_subtree,
    static_location, Attrs, Resolver, LOC_ADDRESS, LOC_TLS,
};
use crate::*;
use ldb_dwarf::consts::*;
use ldb_dwarf::lists::{next_range, ListCursor};
use ldb_dwarf::Die;

/// The context a DIE's children see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    /// The nearest enclosing namespace, type or function DIE (0 at unit
    /// scope).
    pub scope: u64,
    /// The nearest enclosing subprogram DIE (0 outside functions).
    pub func: u64,
    pub in_func: bool,
    /// Number of enclosing inlined subroutines inside `func`.
    pub inline_depth: u32,
}

pub const ROOT_FRAME: Frame = Frame {
    scope: 0,
    func: 0,
    in_func: false,
    inline_depth: 0,
};

/// Whose ranges a range phase is emitting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    /// 0 for the unit itself, else `OWNER_FUNCTION` or `OWNER_INLINE`.
    pub kind: u8,
    pub die: u64,
    pub func: u64,
    pub depth: u32,
}

/// Phases of a scan.
pub const PH_UNIT: u8 = 0;
pub const PH_TYPESIG: u8 = 1;
pub const PH_RANGES: u8 = 2;
pub const PH_DIES: u8 = 3;
pub const PH_END: u8 = 4;

/// Where a scan is. Plain data; the caller keeps it between calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanState {
    pub phase: u8,
    /// Phase after the range phase.
    pub after: u8,
    /// Section offset of the next DIE to read.
    pub next: usize,
    /// Frames in use on the caller's stack.
    pub depth: usize,
    /// A single range waiting to be emitted.
    pub pending: bool,
    pub pend_low: u64,
    pub pend_high: u64,
    /// A range list being drained.
    pub listing: bool,
    pub list_v5: bool,
    pub list: ListCursor,
    pub owner: Owner,
    /// Non-null DIEs read so far (statistics).
    pub dies: u64,
}

/// The state at the start of a unit.
pub fn start() -> ScanState {
    ScanState {
        phase: PH_UNIT,
        after: PH_END,
        next: 0,
        depth: 0,
        pending: false,
        pend_low: 0,
        pend_high: 0,
        listing: false,
        list_v5: false,
        list: ListCursor { off: 0, base: 0 },
        owner: Owner {
            kind: 0,
            die: 0,
            func: 0,
            depth: 0,
        },
        dies: 0,
    }
}

/// True once `next_record` has nothing more to give.
pub fn finished(st: ScanState) -> bool {
    st.phase == PH_END
}

/// Result of one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Out {
    Emit(Record),
    Skip,
    Finish,
}

/// The next record of the unit and the state after it, or `None` at the end.
pub fn next_record(r: Resolver<'_>, st: ScanState, stack: &mut [Frame]) -> Result<Option<(Record, ScanState)>, Error> {
    let fuel = fuel_for(r);
    next_loop(r, st, stack, fuel)
}

/// A bound on the steps without a record: each such step advances the DIE
/// offset (at most the unit length), or moves through one range list (at
/// most its section's length) or ends it, plus the few unit-level steps.
fn fuel_for(r: Resolver<'_>) -> u64 {
    let dies = (r.unit.data.len() as u64).checked_add(4);
    let lists = (r.secs.ranges.len() as u64).checked_add(r.secs.rnglists.len() as u64);
    match (dies, lists) {
        (Some(d), Some(l)) => match l.checked_add(2) {
            Some(l2) => d.checked_mul(l2).unwrap_or(u64::MAX),
            None => u64::MAX,
        },
        _ => u64::MAX,
    }
}

fn next_loop(
    r: Resolver<'_>,
    st: ScanState,
    stack: &mut [Frame],
    fuel: u64,
) -> Result<Option<(Record, ScanState)>, Error> {
    let mut s = st;
    let mut left = fuel;
    while left > 0 {
        let (o, n) = step(r, s, stack)?;
        match o {
            Out::Emit(item) => return Ok(Some((item, n))),
            Out::Finish => return Ok(None),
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
    pub state: ScanState,
    /// True if the unit has no more records.
    pub finished: bool,
}

/// Writes records into `out` until it is full or the unit ends.
pub fn fill(r: Resolver<'_>, st: ScanState, stack: &mut [Frame], out: &mut [Record]) -> Result<Filled, Error> {
    let mut s = st;
    let mut i: usize = 0;
    while i < out.len() {
        match next_record(r, s, stack)? {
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

fn step(r: Resolver<'_>, st: ScanState, stack: &mut [Frame]) -> Result<(Out, ScanState), Error> {
    match st.phase {
        PH_UNIT => unit_step(r, st, stack),
        PH_TYPESIG => typesig_step(r, st),
        PH_RANGES => ranges_step(r, st),
        PH_DIES => die_step(r, st, stack),
        _ => Ok((Out::Finish, st)),
    }
}

// ---------------------------------------------------------------------------
// Unit level

fn unit_step(r: Resolver<'_>, st: ScanState, stack: &mut [Frame]) -> Result<(Out, ScanState), Error> {
    let root = r.unit.root()?;
    if root.is_null() {
        return Ok((Out::Emit(Record::Unit(empty_unit(r))), ended(st)));
    }
    let (a, end) = collect(r.unit, root)?;
    let info = unit_info(r, a, root.has_children)?;
    let walk = walk_root(root, info);
    let s1 = enter_root(st, stack, end, walk, r.unit.header.is_type_unit())?;
    let owner = Owner {
        kind: 0,
        die: root.offset as u64,
        func: 0,
        depth: 0,
    };
    let s2 = code_setup(r, s1, a, owner)?;
    Ok((Out::Emit(Record::Unit(info)), s2))
}

#[allow(clippy::needless_bool)]
fn walk_root(root: Die, info: UnitInfo) -> bool {
    if !root.has_children {
        return false;
    }
    if (info.flags & UF_NEEDS_DWO) == 0 {
        true
    } else {
        false
    }
}

fn enter_root(st: ScanState, stack: &mut [Frame], end: usize, walk: bool, type_unit: bool) -> Result<ScanState, Error> {
    let mut s = st;
    s.next = end;
    s.phase = if type_unit { PH_TYPESIG } else { PH_RANGES };
    s.after = PH_END;
    if !walk {
        return Ok(s);
    }
    s.after = PH_DIES;
    push(stack, s, ROOT_FRAME)
}

fn ended(st: ScanState) -> ScanState {
    let mut s = st;
    s.phase = PH_END;
    s
}

/// The `UnitInfo` flags. A unit is a skeleton (`UF_NEEDS_DWO`) if its header says so
/// (DWARF 5), or if it names a `.dwo` file, is not a split unit and has no children: a
/// GNU DWARF 4 split unit, read from its `.dwo` file, carries `DW_AT_GNU_dwo_name` like
/// its skeleton, but has the unit's entries as children.
fn unit_flags(r: Resolver<'_>, a: Attrs, children: bool) -> u32 {
    let h = r.unit.header;
    let mut f: u32 = 0;
    if h.is_skeleton() || (a.has_dwo_name && !h.is_split() && !children) {
        f |= UF_NEEDS_DWO;
    }
    if a.has_stmt_list {
        f |= UF_HAS_STMT_LIST;
    }
    if r.bases.has_dwo_id {
        f |= UF_HAS_DWO_ID;
    }
    if a.has_low && !r.bases.base_address_pending {
        f |= UF_HAS_LOW_PC;
    }
    if h.is_type_unit() {
        f |= UF_TYPE_UNIT;
    }
    if a.has_language {
        f |= UF_HAS_LANGUAGE;
    }
    f
}

fn unit_info(r: Resolver<'_>, a: Attrs, children: bool) -> Result<UnitInfo, Error> {
    let h = r.unit.header;
    let name = name_ref(r, a.has_name, a.name)?;
    let comp_dir = name_ref(r, a.has_comp_dir, a.comp_dir)?;
    let dwo_name = name_ref(r, a.has_dwo_name, a.dwo_name)?;
    Ok(UnitInfo {
        src: r.src,
        unit_type: h.unit_type,
        version: h.version,
        address_size: h.address_size,
        offset: h.offset as u64,
        end: h.end as u64,
        stmt_list: a.stmt_list,
        dwo_id: r.bases.dwo_id,
        language: a.language,
        low_pc: r.bases.base_address,
        name,
        comp_dir,
        dwo_name,
        flags: unit_flags(r, a, children),
    })
}

fn empty_unit(r: Resolver<'_>) -> UnitInfo {
    let h = r.unit.header;
    UnitInfo {
        src: r.src,
        unit_type: h.unit_type,
        version: h.version,
        address_size: h.address_size,
        offset: h.offset as u64,
        end: h.end as u64,
        stmt_list: 0,
        dwo_id: r.bases.dwo_id,
        language: 0,
        low_pc: 0,
        name: NO_NAME,
        comp_dir: NO_NAME,
        dwo_name: NO_NAME,
        flags: UF_EMPTY,
    }
}

fn typesig_step(r: Resolver<'_>, st: ScanState) -> Result<(Out, ScanState), Error> {
    let h = r.unit.header;
    let die = match h.unit_ref_offset(h.type_offset) {
        Ok(o) => o as u64,
        Err(_) => 0,
    };
    let item = TypeSig {
        src: r.src,
        signature: h.type_signature,
        unit: h.offset as u64,
        type_die: die,
    };
    let mut s = st;
    s.phase = PH_RANGES;
    Ok((Out::Emit(Record::TypeSig(item)), s))
}

// ---------------------------------------------------------------------------
// Ranges

/// Prepares the ranges of a DIE with attributes `a` for the range phase.
fn code_setup(r: Resolver<'_>, st: ScanState, a: Attrs, owner: Owner) -> Result<ScanState, Error> {
    let mut s = st;
    s.owner = owner;
    s.pending = false;
    s.listing = false;
    let (has, lo, hi) = pc_range(r, a)?;
    if has {
        s.pending = true;
        s.pend_low = lo;
        s.pend_high = hi;
        return Ok(s);
    }
    if !a.has_ranges {
        return Ok(s);
    }
    let (v5, c) = range_list(r, a.ranges)?;
    s.listing = true;
    s.list_v5 = v5;
    s.list = c;
    Ok(s)
}

fn range_record(r: Resolver<'_>, o: Owner, low: u64, high: u64) -> Record {
    if o.kind == 0 {
        return Record::UnitRange(UnitRange {
            source: URS_UNIT,
            src: r.src,
            low,
            high,
            unit: r.unit.header.offset as u64,
        });
    }
    Record::CodeRange(CodeRange {
        owner: o.kind,
        src: r.src,
        depth: o.depth,
        low,
        high,
        die: o.die,
        func: o.func,
        unit: r.unit.header.offset as u64,
    })
}

fn ranges_step(r: Resolver<'_>, st: ScanState) -> Result<(Out, ScanState), Error> {
    if st.pending {
        let mut s = st;
        s.pending = false;
        let item = range_record(r, st.owner, st.pend_low, st.pend_high);
        return Ok((Out::Emit(item), s));
    }
    if st.listing {
        return list_step(r, st);
    }
    let mut s = st;
    s.phase = st.after;
    Ok((Out::Skip, s))
}

fn list_step(r: Resolver<'_>, st: ScanState) -> Result<(Out, ScanState), Error> {
    let sec = list_section(r, st.list_v5);
    let ctx = list_context(r, st.list_v5);
    match next_range(sec, ctx, st.list)? {
        None => {
            let mut s = st;
            s.listing = false;
            Ok((Out::Skip, s))
        }
        Some((rg, c)) => {
            let mut s = st;
            s.list = c;
            if rg.begin < rg.end {
                Ok((Out::Emit(range_record(r, st.owner, rg.begin, rg.end)), s))
            } else {
                Ok((Out::Skip, s))
            }
        }
    }
}

fn to_ranges(st: ScanState) -> ScanState {
    let mut s = st;
    s.phase = PH_RANGES;
    s.after = PH_DIES;
    s
}

// ---------------------------------------------------------------------------
// DIEs

const C_OTHER: u8 = 0;
const C_FUNCTION: u8 = 1;
const C_VARIABLE: u8 = 2;
const C_TYPE_SCOPE: u8 = 3;
const C_TYPE: u8 = 4;
const C_NAMESPACE: u8 = 5;
const C_INLINE: u8 = 6;
const C_BLOCK: u8 = 7;
const C_MEMBER: u8 = 8;

fn class_of(tag: u64) -> u8 {
    match tag {
        DW_TAG_subprogram => C_FUNCTION,
        DW_TAG_variable => C_VARIABLE,
        DW_TAG_structure_type | DW_TAG_class_type | DW_TAG_union_type | DW_TAG_interface_type => C_TYPE_SCOPE,
        DW_TAG_enumeration_type
        | DW_TAG_typedef
        | DW_TAG_base_type
        | DW_TAG_template_alias
        | DW_TAG_unspecified_type => C_TYPE,
        DW_TAG_namespace | DW_TAG_module => C_NAMESPACE,
        DW_TAG_inlined_subroutine => C_INLINE,
        DW_TAG_lexical_block | DW_TAG_try_block | DW_TAG_catch_block => C_BLOCK,
        DW_TAG_member => C_MEMBER,
        _ => C_OTHER,
    }
}

/// Pushes `f` for the children of the DIE just read.
fn push(stack: &mut [Frame], st: ScanState, f: Frame) -> Result<ScanState, Error> {
    if st.depth >= stack.len() {
        return Err(Error::TooDeep);
    }
    stack[st.depth] = f;
    let mut s = st;
    s.depth = st.depth + 1;
    Ok(s)
}

/// After a null entry at `next - 1..`: closes the innermost frame.
fn pop(st: ScanState, next: usize) -> ScanState {
    let mut s = st;
    s.next = next;
    if s.depth > 0 {
        s.depth -= 1;
    }
    if s.depth == 0 {
        s.phase = PH_END;
    }
    s
}

fn die_step(r: Resolver<'_>, st: ScanState, stack: &mut [Frame]) -> Result<(Out, ScanState), Error> {
    if st.depth == 0 || st.next >= r.unit.data.len() {
        return Ok((Out::Skip, ended(st)));
    }
    if st.depth > stack.len() {
        return Err(Error::BadState);
    }
    let ctx = stack[st.depth - 1];
    let d = r.unit.die_at(st.next)?;
    if d.is_null() {
        return Ok((Out::Skip, pop(st, d.attrs_off)));
    }
    let mut s = st;
    s.dies = st.dies.wrapping_add(1);
    match class_of(d.tag) {
        C_FUNCTION => function_step(r, s, stack, d, ctx),
        C_VARIABLE => variable_step(r, s, d, ctx),
        C_TYPE_SCOPE => named_step(r, s, stack, d, ctx, CLASS_TYPE, true),
        C_TYPE => named_step(r, s, stack, d, ctx, CLASS_TYPE, false),
        C_NAMESPACE => named_step(r, s, stack, d, ctx, CLASS_NAMESPACE, true),
        C_INLINE => inline_step(r, s, stack, d, ctx),
        C_BLOCK => block_step(r, s, stack, d, ctx),
        C_MEMBER => member_step(r, s, d, ctx),
        _ => other_step(r, s, d),
    }
}

/// Moves past a DIE whose attributes end at `end`: into its children
/// (pushing `child`) if `walk`, else past its subtree.
#[allow(clippy::too_many_arguments)]
fn descend(
    r: Resolver<'_>,
    st: ScanState,
    stack: &mut [Frame],
    d: Die,
    a: Attrs,
    end: usize,
    walk: bool,
    child: Frame,
) -> Result<ScanState, Error> {
    let mut s = st;
    s.next = end;
    if !d.has_children {
        return Ok(s);
    }
    if walk {
        return push(stack, s, child);
    }
    s.next = skip_subtree(r.unit, d, a, end)?;
    Ok(s)
}

fn entity_flags(a: Attrs, has_pc: bool, loc: u8, ctx: Frame) -> u32 {
    let mut f: u32 = 0;
    if a.external {
        f |= EF_EXTERNAL;
    }
    if a.declaration {
        f |= EF_DECLARATION;
    }
    if has_pc {
        f |= EF_HAS_PC;
    } else if a.has_ranges {
        f |= EF_HAS_RANGES;
    }
    if a.inline {
        f |= EF_INLINE;
    }
    if loc == LOC_ADDRESS {
        f |= EF_HAS_ADDRESS;
    }
    if loc == LOC_TLS {
        f |= EF_TLS;
    }
    if a.has_byte_size {
        f |= EF_HAS_BYTE_SIZE;
    }
    if a.has_decl_file || a.has_decl_line {
        f |= EF_HAS_DECL;
    }
    if ctx.in_func {
        f |= EF_IN_FUNCTION;
    }
    f
}

/// `DW_AT_specification`, or else `DW_AT_signature`.
fn spec_of(r: Resolver<'_>, a: Attrs) -> (u64, u8) {
    if a.has_spec {
        return reference(r, true, a.spec);
    }
    reference(r, a.has_signature, a.signature)
}

fn entity(r: Resolver<'_>, d: Die, a: Attrs, ctx: Frame, class: u8) -> Result<Entity, Error> {
    let name = name_ref(r, a.has_name, a.name)?;
    let linkage = name_ref(r, a.has_linkage, a.linkage)?;
    let (spec, spec_kind) = spec_of(r, a);
    let (origin, origin_kind) = reference(r, a.has_origin, a.origin);
    let (has_pc, low, high) = pc_range(r, a)?;
    let (loc, address) = static_location(r, a)?;
    Ok(Entity {
        class,
        src: r.src,
        tag: d.tag as u16,
        flags: entity_flags(a, has_pc, loc, ctx),
        die: d.offset as u64,
        unit: r.unit.header.offset as u64,
        scope: ctx.scope,
        spec,
        spec_kind,
        origin,
        origin_kind,
        decl_file: a.decl_file,
        decl_line: a.decl_line,
        low,
        high,
        address,
        byte_size: a.byte_size,
        name,
        linkage,
    })
}

fn function_step(
    r: Resolver<'_>,
    st: ScanState,
    stack: &mut [Frame],
    d: Die,
    ctx: Frame,
) -> Result<(Out, ScanState), Error> {
    let (a, end) = collect(r.unit, d)?;
    let e = entity(r, d, a, ctx, CLASS_FUNCTION)?;
    let me = d.offset as u64;
    let child = Frame {
        scope: me,
        func: me,
        in_func: true,
        inline_depth: 0,
    };
    let s1 = descend(r, st, stack, d, a, end, true, child)?;
    let owner = Owner {
        kind: OWNER_FUNCTION,
        die: me,
        func: me,
        depth: 0,
    };
    let s2 = code_setup(r, s1, a, owner)?;
    Ok((Out::Emit(Record::Entity(e)), to_ranges(s2)))
}

/// The offset after `d` and its subtree, whose attributes end at `end`.
fn past_subtree(r: Resolver<'_>, d: Die, a: Attrs, end: usize) -> Result<usize, Error> {
    if !d.has_children {
        return Ok(end);
    }
    skip_subtree(r.unit, d, a, end)
}

fn keep_variable(e: Entity, ctx: Frame) -> bool {
    if !ctx.in_func {
        return true;
    }
    (e.flags & (EF_HAS_ADDRESS | EF_TLS)) > 0
}

fn variable_step(r: Resolver<'_>, st: ScanState, d: Die, ctx: Frame) -> Result<(Out, ScanState), Error> {
    let (a, end) = collect(r.unit, d)?;
    let e = entity(r, d, a, ctx, CLASS_VARIABLE)?;
    let mut s = st;
    s.next = past_subtree(r, d, a, end)?;
    if keep_variable(e, ctx) {
        return Ok((Out::Emit(Record::Entity(e)), s));
    }
    Ok((Out::Skip, s))
}

/// A data member: only a static member declaration (DWARF 4 and earlier
/// describe those as `DW_TAG_member` with `DW_AT_declaration`; the
/// definition's `DW_AT_specification` points to it) becomes a variable.
fn member_step(r: Resolver<'_>, st: ScanState, d: Die, ctx: Frame) -> Result<(Out, ScanState), Error> {
    let (a, end) = collect(r.unit, d)?;
    let mut s = st;
    s.next = past_subtree(r, d, a, end)?;
    if !a.declaration {
        return Ok((Out::Skip, s));
    }
    let e = entity(r, d, a, ctx, CLASS_VARIABLE)?;
    Ok((Out::Emit(Record::Entity(e)), s))
}

#[allow(clippy::too_many_arguments)]
fn named_step(
    r: Resolver<'_>,
    st: ScanState,
    stack: &mut [Frame],
    d: Die,
    ctx: Frame,
    class: u8,
    walk: bool,
) -> Result<(Out, ScanState), Error> {
    let (a, end) = collect(r.unit, d)?;
    let e = entity(r, d, a, ctx, class)?;
    let child = Frame {
        scope: d.offset as u64,
        func: ctx.func,
        in_func: ctx.in_func,
        inline_depth: ctx.inline_depth,
    };
    let s = descend(r, st, stack, d, a, end, walk, child)?;
    Ok((Out::Emit(Record::Entity(e)), s))
}

fn inline_record(r: Resolver<'_>, d: Die, a: Attrs, ctx: Frame, depth: u32) -> Result<Inline, Error> {
    let (origin, origin_kind) = reference(r, a.has_origin, a.origin);
    let (has_pc, low, high) = pc_range(r, a)?;
    let mut flags: u32 = 0;
    if has_pc {
        flags |= IF_HAS_PC;
    } else if a.has_ranges {
        flags |= IF_HAS_RANGES;
    }
    if !ctx.in_func {
        flags |= IF_NO_FUNC;
    }
    Ok(Inline {
        src: r.src,
        origin_kind,
        depth,
        flags,
        die: d.offset as u64,
        unit: r.unit.header.offset as u64,
        func: ctx.func,
        origin,
        call_file: a.call_file,
        call_line: a.call_line,
        call_column: a.call_column,
        low,
        high,
    })
}

fn inline_step(
    r: Resolver<'_>,
    st: ScanState,
    stack: &mut [Frame],
    d: Die,
    ctx: Frame,
) -> Result<(Out, ScanState), Error> {
    let (a, end) = collect(r.unit, d)?;
    let depth = ctx.inline_depth.checked_add(1).unwrap_or(u32::MAX);
    let item = inline_record(r, d, a, ctx, depth)?;
    let child = Frame {
        scope: ctx.scope,
        func: ctx.func,
        in_func: ctx.in_func,
        inline_depth: depth,
    };
    let s1 = descend(r, st, stack, d, a, end, true, child)?;
    let owner = Owner {
        kind: OWNER_INLINE,
        die: d.offset as u64,
        func: ctx.func,
        depth,
    };
    let s2 = code_setup(r, s1, a, owner)?;
    Ok((Out::Emit(Record::Inline(item)), to_ranges(s2)))
}

fn block_step(
    r: Resolver<'_>,
    st: ScanState,
    stack: &mut [Frame],
    d: Die,
    ctx: Frame,
) -> Result<(Out, ScanState), Error> {
    let end = r.unit.attrs_end(d)?;
    let mut s = st;
    s.next = end;
    if !d.has_children {
        return Ok((Out::Skip, s));
    }
    let s1 = push(stack, s, ctx)?;
    Ok((Out::Skip, s1))
}

fn other_step(r: Resolver<'_>, st: ScanState, d: Die) -> Result<(Out, ScanState), Error> {
    let mut s = st;
    if d.has_children {
        s.next = r.unit.sibling(d)?;
        return Ok((Out::Skip, s));
    }
    s.next = r.unit.attrs_end(d)?;
    Ok((Out::Skip, s))
}
