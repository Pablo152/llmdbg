//! Name hashes for the name table.
//!
//! A component (one level of a qualified name, such as `vector<int>`) hashes
//! to `component_hash(bytes)`: 64-bit FNV-1a followed by the SplitMix64
//! finaliser. A qualified name `c0::c1::...::ck` (outermost first) hashes to
//! `sum(component_hash(ci) * M^(k-i))` modulo 2^64 with the odd constant
//! `M = HASH_MUL`, so the query side folds left to right (Horner) and the
//! index side, which finds the components innermost first by following
//! scope links, folds right to left with no buffer; both give the same
//! value. A one-component name hashes to its component hash, so the hash
//! of a function's last component equals the full hash of a top-level
//! function of that name, and one search finds both kinds of entry.
//!
//! `qualified_hash` splits a query at `::` outside `<...>` and `(...)`, so
//! template arguments such as `vector<std::string>` stay one component.
//! Anonymous namespaces are the component `(anonymous namespace)`, other
//! unnamed scopes `(anonymous)`.

use crate::lookup::{entity_at, entity_by_die, type_sig_for};
use crate::*;

pub const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
pub const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
pub const HASH_MUL: u64 = 0x9e37_79b9_7f4a_7c15;

/// Most specification/origin links followed to find a name.
pub const MAX_HOPS: usize = 16;
/// Most scopes folded into a qualified name.
pub const MAX_SCOPES: usize = 64;

const ANON_NAMESPACE: [u8; 21] = [
    b'(', b'a', b'n', b'o', b'n', b'y', b'm', b'o', b'u', b's', b' ', b'n', b'a', b'm', b'e', b's', b'p', b'a', b'c',
    b'e', b')',
];
const ANON: [u8; 11] = [b'(', b'a', b'n', b'o', b'n', b'y', b'm', b'o', b'u', b's', b')'];

/// SplitMix64 finaliser.
pub fn mix(h: u64) -> u64 {
    let mut x = h;
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    x
}

/// The hash of one name component.
pub fn component_hash(s: &[u8]) -> u64 {
    let mut h = FNV_OFFSET;
    let mut i: usize = 0;
    while i < s.len() {
        h = (h ^ (s[i] as u64)).wrapping_mul(FNV_PRIME);
        i += 1;
    }
    mix(h)
}

/// The hash of a qualified name written with `::` separators.
pub fn qualified_hash(q: &[u8]) -> u64 {
    let mut acc: u64 = 0;
    let mut cur = FNV_OFFSET;
    let mut depth: usize = 0;
    let mut i: usize = 0;
    while i < q.len() {
        let c = q[i];
        if c == b':' && depth == 0 && i + 1 < q.len() && q[i + 1] == b':' {
            acc = acc.wrapping_mul(HASH_MUL).wrapping_add(mix(cur));
            cur = FNV_OFFSET;
            i += 2;
        } else {
            if (c == b'<' || c == b'(') && depth < q.len() {
                depth += 1;
            } else if (c == b'>' || c == b')') && depth > 0 {
                depth -= 1;
            }
            cur = (cur ^ (c as u64)).wrapping_mul(FNV_PRIME);
            i += 1;
        }
    }
    acc.wrapping_mul(HASH_MUL).wrapping_add(mix(cur))
}

/// The hashes under which an entity goes into the name table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameHashes {
    /// False for an entity with no name (after following links).
    pub has_name: bool,
    /// Hash of the last component (the DWARF name).
    pub last: u64,
    /// Hash of the full qualified name.
    pub full: u64,
    /// False if a scope could not be found (the full hash then covers only
    /// the scopes found) or the scope chain was longer than `MAX_SCOPES`.
    pub complete: bool,
    pub has_linkage: bool,
    /// `component_hash` of the linkage name.
    pub linkage: u64,
}

/// The tables names are resolved in: entities sorted by DIE, and type
/// units sorted by signature (may be empty).
#[derive(Debug, Clone, Copy)]
pub struct Tables<'a> {
    pub entities: &'a [u8],
    pub sigs: &'a [u8],
}

/// The entity `e` follows its specification (or type signature) or
/// abstract origin links to, until one has a name (at most `MAX_HOPS`
/// links; a link that cannot be followed in the tables stops the walk).
/// The scope of a name is the scope of the entity that has it: for a
/// method defined outside its class, the declaration's class.
pub fn naming_entity(t: Tables<'_>, e: Entity) -> Result<Entity, Error> {
    let mut cur = e;
    let mut hops: usize = 0;
    while hops < MAX_HOPS {
        if !cur.name.is_none() {
            return Ok(cur);
        }
        match follow(t, cur)? {
            None => return Ok(cur),
            Some(n) => cur = n,
        }
        hops += 1;
    }
    Ok(cur)
}

/// The entity `e`'s specification (or else abstract origin) points to.
fn follow(t: Tables<'_>, e: Entity) -> Result<Option<Entity>, Error> {
    if e.spec_kind == REF_UNIT || e.spec_kind == REF_INFO {
        return target(t.entities, e.spec, e.spec_kind, e.src);
    }
    if e.spec_kind == REF_SIG8 {
        return signature_target(t, e.spec);
    }
    if e.origin_kind == REF_UNIT || e.origin_kind == REF_INFO {
        return target(t.entities, e.origin, e.origin_kind, e.src);
    }
    Ok(None)
}

fn target(t: &[u8], die: u64, kind: u8, src: u8) -> Result<Option<Entity>, Error> {
    let s = if kind == REF_INFO { SRC_INFO } else { src };
    match entity_by_die(t, die, s)? {
        None => Ok(None),
        Some(i) => Ok(Some(entity_at(t, i)?)),
    }
}

/// The type a `DW_AT_signature` names.
fn signature_target(t: Tables<'_>, sig: u64) -> Result<Option<Entity>, Error> {
    match type_sig_for(t.sigs, sig)? {
        None => Ok(None),
        Some(s) => target(t.entities, s.type_die, REF_UNIT, s.src),
    }
}

/// The hash of the name `n`, or of the anonymous placeholder.
fn component_of(secs: NameSections<'_>, n: Entity) -> Result<u64, Error> {
    if !n.name.is_none() {
        return name_hash(secs, n.name);
    }
    if n.class == CLASS_NAMESPACE {
        return Ok(component_hash(&ANON_NAMESPACE));
    }
    Ok(component_hash(&ANON))
}

/// One scope: its component hash and its own scope.
fn scope_step(t: Tables<'_>, secs: NameSections<'_>, scope: u64, src: u8) -> Result<Option<(u64, u64, u8)>, Error> {
    let i = match entity_by_die(t.entities, scope, src)? {
        None => return Ok(None),
        Some(i) => i,
    };
    let s = entity_at(t.entities, i)?;
    let n = naming_entity(t, s)?;
    let h = component_of(secs, n)?;
    Ok(Some((h, n.scope, n.src)))
}

/// Folds the scopes from `scope` outward into `acc` (whose innermost
/// component is already in): returns (hash, complete).
fn scope_hash(t: Tables<'_>, secs: NameSections<'_>, scope: u64, src: u8, acc: u64) -> Result<(u64, bool), Error> {
    let mut h = acc;
    let mut pow = HASH_MUL;
    let mut sc = scope;
    let mut sc_src = src;
    let mut hops: usize = 0;
    while hops < MAX_SCOPES {
        if sc == 0 {
            return Ok((h, true));
        }
        match scope_step(t, secs, sc, sc_src)? {
            None => return Ok((h, false)),
            Some((c, parent, parent_src)) => {
                h = h.wrapping_add(pow.wrapping_mul(c));
                pow = pow.wrapping_mul(HASH_MUL);
                sc = parent;
                sc_src = parent_src;
            }
        }
        hops += 1;
    }
    Ok((h, false))
}

/// The component hash of the bytes of `n`.
pub fn name_hash(secs: NameSections<'_>, n: NameRef) -> Result<u64, Error> {
    let b = name_bytes(secs, n)?;
    Ok(component_hash(b))
}

fn is_some_name(n: NameRef) -> bool {
    if n.is_none() {
        false
    } else {
        true
    }
}

/// The linkage name of `e`, or of the entity that names it.
fn linkage_of(e: Entity, named: Entity) -> NameRef {
    if e.linkage.is_none() {
        return named.linkage;
    }
    e.linkage
}

/// The name-table hashes of entity `e`, resolving names and scopes in `t`.
pub fn entity_hashes(t: Tables<'_>, secs: NameSections<'_>, e: Entity) -> Result<NameHashes, Error> {
    let named = naming_entity(t, e)?;
    let lk = linkage_of(e, named);
    let lh = name_hash(secs, lk)?;
    let has_lk = is_some_name(lk);
    if named.name.is_none() {
        return Ok(NameHashes {
            has_name: false,
            last: 0,
            full: 0,
            complete: false,
            has_linkage: has_lk,
            linkage: lh,
        });
    }
    let last = name_hash(secs, named.name)?;
    let (full, complete) = scope_hash(t, secs, named.scope, named.src, last)?;
    Ok(NameHashes {
        has_name: true,
        last,
        full,
        complete,
        has_linkage: has_lk,
        linkage: lh,
    })
}

/// The hash of an ELF symbol's name.
pub fn symbol_hash(secs: NameSections<'_>, s: ElfSymbol) -> Result<u64, Error> {
    name_hash(secs, s.name)
}
