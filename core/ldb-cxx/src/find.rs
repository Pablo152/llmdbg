//! Data member lookup, as gdb's `value['name']`: the named non-static
//! members of a structure first, then, in order, those of its base classes
//! and anonymous members (unions), depth first. The search keeps an explicit
//! stack (`MAX_NEST` levels) and is bounded by `FIND_FUEL` entries read.
//!
//! `Place` chains lookups: `hop(d, hop(d, root(t), b"_M_impl")?, b"_M_start")`
//! is `t::_M_impl::_M_start`, with the byte offsets added up.

use crate::consts::*;
use crate::dies::*;
use crate::Error;
use ldb_dwarf::consts::*;
use ldb_dwarf::AttrValue;

/// A member found by a lookup chain.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub found: bool,
    /// Byte offset from the start of the chain's root.
    pub off: u64,
    /// Section offset of the member's entry.
    pub die: usize,
    /// The member's `DW_AT_type`.
    pub ty: AttrValue,
    pub has_ty: bool,
    /// The member's type after typedefs and qualifiers, if local (else 0).
    pub tdie: usize,
}

pub const NOWHERE: Place = Place {
    found: false,
    off: 0,
    die: 0,
    ty: AttrValue::Udata(0),
    has_ty: false,
    tdie: 0,
};

/// The start of a chain: the type entry `owner` itself.
pub fn root(owner: usize) -> Place {
    let mut p = NOWHERE;
    p.found = nonzero(owner);
    p.tdie = owner;
    p
}

/// `x != 0` (kept out of struct initialisers for Aeneas).
fn nonzero(x: usize) -> bool {
    x != 0
}

/// The member `name` of the type a place has.
pub fn hop(d: Dies<'_>, p: Place, name: &[u8]) -> Result<Place, Error> {
    if !p.found || p.tdie == 0 {
        return Ok(NOWHERE);
    }
    let f = field(d, p.tdie, name)?;
    if !f.found {
        return Ok(NOWHERE);
    }
    let off = match p.off.checked_add(f.off) {
        Some(o) => o,
        None => return Ok(NOWHERE),
    };
    let mut r = f;
    r.off = off;
    Ok(r)
}

/// One structure being searched.
#[derive(Debug, Clone, Copy)]
struct Level {
    first: usize,
    cur: usize,
    /// Offset of this structure from the searched one.
    base: u64,
    /// 0: looking at the members; 1: going into bases and anonymous
    /// members.
    pass: u8,
}

const NO_LEVEL: Level = Level {
    first: 0,
    cur: 0,
    base: 0,
    pass: 0,
};

#[derive(Debug, Clone, Copy)]
struct Search {
    stack: [Level; MAX_NEST],
    n: usize,
}

enum Visit {
    Hit(Place),
    Next(Search),
}

/// The non-static data member `name` of the structure entry `owner`
/// (section offset), searched as described in the module documentation.
pub fn field(d: Dies<'_>, owner: usize, name: &[u8]) -> Result<Place, Error> {
    let first = first_child(d, owner)?;
    let mut s = Search {
        stack: [NO_LEVEL; MAX_NEST],
        n: 0,
    };
    if first != 0 {
        s.stack[0] = Level {
            first,
            cur: first,
            base: 0,
            pass: 0,
        };
        s.n = 1;
    }
    search(d, s, name)
}

fn search(d: Dies<'_>, s: Search, name: &[u8]) -> Result<Place, Error> {
    let mut t = s;
    let mut fuel: u32 = 0;
    while t.n > 0 && fuel < FIND_FUEL {
        match visit(d, t, name)? {
            Visit::Hit(p) => return Ok(p),
            Visit::Next(u) => t = u,
        }
        fuel += 1;
    }
    Ok(NOWHERE)
}

/// Looks at the entry under the top level's cursor.
fn visit(d: Dies<'_>, s: Search, name: &[u8]) -> Result<Visit, Error> {
    if s.n == 0 || s.n > MAX_NEST {
        let mut t = s;
        t.n = 0;
        return Ok(Visit::Next(t));
    }
    let lv = s.stack[s.n - 1];
    if lv.cur == 0 {
        return Ok(Visit::Next(end_level(s, lv)));
    }
    let i = info(d, lv.cur)?;
    if i.tag == 0 {
        return Ok(Visit::Next(end_level(s, lv)));
    }
    let next = next_sibling(d, lv.cur)?;
    let s1 = set_cur(s, lv, next);
    if lv.pass == 0 {
        return check_member(d, s1, lv, i, name);
    }
    if descends(d, i)? {
        return Ok(Visit::Next(push_level(d, s1, lv, i)?));
    }
    Ok(Visit::Next(s1))
}

/// The top level with its cursor at `next`.
fn set_cur(s: Search, lv: Level, next: usize) -> Search {
    let mut t = s;
    let mut l = lv;
    l.cur = next;
    if s.n > 0 && s.n <= MAX_NEST {
        t.stack[s.n - 1] = l;
    }
    t
}

/// The end of a level's children: the second pass, or back to the level
/// below.
fn end_level(s: Search, lv: Level) -> Search {
    let mut t = s;
    if lv.pass == 0 {
        let mut l = lv;
        l.pass = 1;
        l.cur = lv.first;
        if s.n > 0 && s.n <= MAX_NEST {
            t.stack[s.n - 1] = l;
        }
        return t;
    }
    if t.n > 0 {
        t.n -= 1;
    }
    t
}

/// A hit if `i` is the non-static member `name`.
fn check_member(
    d: Dies<'_>,
    s: Search,
    lv: Level,
    i: Info,
    name: &[u8],
) -> Result<Visit, Error> {
    if i.tag != DW_TAG_member || !i.has_name || i.external || i.declaration {
        return Ok(Visit::Next(s));
    }
    let n = name_of(d, i)?;
    if !same(n, name) {
        return Ok(Visit::Next(s));
    }
    let off = match member_offset(d, i) {
        Some(o) => match lv.base.checked_add(o) {
            Some(x) => x,
            None => return Ok(Visit::Next(s)),
        },
        None => return Ok(Visit::Next(s)),
    };
    let p = place_of(d, i, off)?;
    Ok(Visit::Hit(p))
}

/// Slice equality (`!=` on slices is not modelled by Aeneas).
fn same(a: &[u8], b: &[u8]) -> bool {
    a == b
}

/// The place of member `i` at byte offset `off`.
fn place_of(d: Dies<'_>, i: Info, off: u64) -> Result<Place, Error> {
    let t = stripped_type(d, i)?;
    Ok(Place {
        found: true,
        off,
        die: i.off,
        ty: i.ty,
        has_ty: i.has_ty,
        tdie: t,
    })
}

/// True for the entries the second pass goes into: base classes and
/// anonymous non-static members.
fn descends(d: Dies<'_>, i: Info) -> Result<bool, Error> {
    if i.tag == DW_TAG_inheritance {
        return Ok(true);
    }
    if i.tag != DW_TAG_member || i.external || i.declaration {
        return Ok(false);
    }
    let n = name_of(d, i)?;
    Ok(n.len() == 0)
}

/// Pushes the structure of base or anonymous member `i` (skipped if its
/// type is not local, has no children, the offset is not a constant, or
/// the stack is full).
fn push_level(d: Dies<'_>, s: Search, lv: Level, i: Info) -> Result<Search, Error> {
    if s.n >= MAX_NEST {
        return Ok(s);
    }
    let t = stripped_type(d, i)?;
    if t == 0 {
        return Ok(s);
    }
    let first = first_child(d, t)?;
    if first == 0 {
        return Ok(s);
    }
    let o = match member_offset(d, i) {
        Some(x) => x,
        None => return Ok(s),
    };
    let base = match lv.base.checked_add(o) {
        Some(b) => b,
        None => return Ok(s),
    };
    let mut r = s;
    r.stack[s.n] = Level {
        first,
        cur: first,
        base,
        pass: 0,
    };
    r.n = s.n + 1;
    Ok(r)
}

// ---------------------------------------------------------------------------
// Bases

/// A base class found by `base_named`.
#[derive(Debug, Clone, Copy)]
pub struct Base {
    pub found: bool,
    pub off: u64,
    /// The base's type entry after typedefs (local), or 0.
    pub tdie: usize,
}

pub const NO_BASE: Base = Base {
    found: false,
    off: 0,
    tdie: 0,
};

/// The first direct base class of `owner` whose (local) type is named with
/// prefix `prefix` (any base for an empty prefix).
pub fn base_named(d: Dies<'_>, owner: usize, prefix: &[u8]) -> Result<Base, Error> {
    let first = first_child(d, owner)?;
    base_walk(d, first, prefix)
}

fn base_walk(d: Dies<'_>, first: usize, prefix: &[u8]) -> Result<Base, Error> {
    let mut cur = first;
    let mut fuel: u32 = 0;
    while cur != 0 && fuel < MAX_CHILDREN {
        let i = info(d, cur)?;
        if i.tag == 0 {
            return Ok(NO_BASE);
        }
        if i.tag == DW_TAG_inheritance {
            let b = base_if_named(d, i, prefix)?;
            if b.found {
                return Ok(b);
            }
        }
        cur = next_sibling(d, cur)?;
        fuel += 1;
    }
    Ok(NO_BASE)
}

/// The base `i` if its type's name starts with `prefix`.
fn base_if_named(d: Dies<'_>, i: Info, prefix: &[u8]) -> Result<Base, Error> {
    let t = stripped_type(d, i)?;
    if t == 0 {
        return Ok(NO_BASE);
    }
    let ti = info(d, t)?;
    let n = name_of(d, ti)?;
    if !starts(n, prefix) {
        return Ok(NO_BASE);
    }
    match member_offset(d, i) {
        Some(o) => Ok(Base {
            found: true,
            off: o,
            tdie: t,
        }),
        None => Ok(NO_BASE),
    }
}

/// The first template type argument of `owner`, or of its first base, and
/// so on down at most four levels, as a local stripped entry (0 if none):
/// the node type of a node allocator (`std::allocator<_List_node<int>>`
/// has it as an argument in clang's DWARF, through its
/// `__new_allocator<_List_node<int>>` base in GCC's).
pub fn deep_targ(d: Dies<'_>, owner: usize) -> Result<usize, Error> {
    let mut cur = owner;
    let mut k: u32 = 0;
    while cur != 0 && k < 4 {
        let t = targ(d, cur, 0, false)?;
        if t.found && t.has_ty {
            let l = local(d, t.ty);
            if l == 0 {
                return Ok(0);
            }
            return strip(d, l);
        }
        let b = base_named(d, cur, &[])?;
        cur = b.tdie;
        k += 1;
    }
    Ok(0)
}
