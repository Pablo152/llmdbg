//! The compiled expression: the source text, postfix nodes with their
//! static types, identifiers and type names. Plain fixed-size data, built
//! by `parse` and completed by `check`; `eval` only reads it.

use crate::consts::*;
use ldb_cxx::consts::KIND_NONE;
use ldb_cxx::recog::{Lay, NO_LAY};
use ldb_fmt::ty::{Ref, NO_REF};
use ldb_fmt::TypeRef;

/// A type as the expression sees it: a DWARF type DIE (`prim == P_DIE`) or
/// a primitive C type, with `ptr` pointer levels on top. `dim` > 0 names a
/// sub-array of a multi-dimensional array DIE (the array seen from that
/// dimension).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ty {
    pub prim: u8,
    pub ptr: u8,
    pub dim: u8,
    pub die: Ref,
}

pub const NO_TY: Ty = Ty {
    prim: P_VOID,
    ptr: 0,
    dim: 0,
    die: NO_REF,
};

/// The primitive type `p`.
pub fn prim_ty(p: u8) -> Ty {
    Ty {
        prim: p,
        ptr: 0,
        dim: 0,
        die: NO_REF,
    }
}

/// The DWARF type `r`.
pub fn die_ty(r: Ref) -> Ty {
    Ty {
        prim: P_DIE,
        ptr: 0,
        dim: 0,
        die: r,
    }
}

/// What a type is, as far as the operations are concerned: filled in by the
/// checker from the DIEs (or the primitive), so evaluation needs no DWARF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cls {
    /// `K_*`.
    pub kind: u8,
    pub size: u64,
    pub has_size: bool,
    pub signed: bool,
    /// Integers: the DWARF encoding (`DW_ATE_*`; 0 for enumerations);
    /// floats: `DW_ATE_float`.
    pub enc: u8,
    /// Floats: the format (`ldb_fmt::float::FF_*`).
    pub fmt: u8,
    /// Integers: the character kind (`ldb_fmt::ty::CK_*`).
    pub ck: u8,
    pub is_enum: bool,
    /// Pointers and references: the pointee; arrays: the element type.
    pub target: Ty,
    /// Size of `target` (`has_tsize` false if unknown: `void`, an
    /// incomplete structure, a variable-length array).
    pub tsize: u64,
    pub has_tsize: bool,
    /// Arrays: the element count of this dimension.
    pub count: u64,
    /// The DIE the type resolves to (structures, enumerations, arrays):
    /// typedefs and qualifiers removed.
    pub die: Ref,
    /// A structure declared but not defined here (no members, no size).
    pub decl: bool,
}

pub const NO_CLS: Cls = Cls {
    kind: K_NONE,
    size: 0,
    has_size: false,
    signed: false,
    enc: 0,
    fmt: 0,
    ck: 0,
    is_enum: false,
    target: NO_TY,
    tsize: 0,
    has_tsize: false,
    count: 0,
    die: NO_REF,
    decl: false,
};

/// One node of the postfix program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    /// `N_*`.
    pub op: u8,
    /// `NF_*`.
    pub flags: u8,
    /// The source span of the subexpression (byte offsets).
    pub start: u16,
    pub end: u16,
    /// Operands from the parser (see the `N_*` constants), and the bits of
    /// constants.
    pub a: u64,
    pub b: u64,
    /// The static type of the node's value, and its class.
    pub ty: Ty,
    pub cls: Cls,
    /// A constant from the checker: member offset (`N_MEMBER`, `N_ARROW`,
    /// `N_IDENT` with `NF_THIS`), element size (`N_INDEX`), scale (pointer
    /// arithmetic), size (`sizeof`).
    pub k: u64,
    /// Binary operations: `OK_*`, and the common integer size and signedness
    /// or the float format.
    pub opk: u8,
    pub op_size: u8,
    pub op_signed: bool,
    /// Bit fields: the first bit (below 8) after byte offset `k`, and the
    /// width.
    pub bit_off: u16,
    pub bit_size: u16,
    /// `N_INDEX`, `N_DEREF`, `N_ARROW` on a C++ standard-library object:
    /// 1 + its entry in `Expr::cxs` (0 for the built-in operators).
    pub cx: u8,
}

pub const NO_NODE: Node = Node {
    op: N_NONE,
    flags: 0,
    start: 0,
    end: 0,
    a: 0,
    b: 0,
    ty: NO_TY,
    cls: NO_CLS,
    k: 0,
    opk: OK_NONE,
    op_size: 0,
    op_signed: false,
    bit_off: 0,
    bit_size: 0,
    cx: 0,
};

/// A C++ standard-library object an operator applies to: its kind
/// (`ldb_cxx::consts::KIND_*`) and the layout ldb-cxx recognised, which the
/// evaluator's view reads.
#[derive(Debug, Clone, Copy)]
pub struct Cx {
    pub kind: u8,
    pub lay: Lay,
}

pub const NO_CX: Cx = Cx {
    kind: KIND_NONE,
    lay: NO_LAY,
};

/// A source span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: u16,
    pub end: u16,
}

pub const NO_SPAN: Span = Span { start: 0, end: 0 };

/// A type name of a cast or `sizeof`: a primitive (`prim`), or a name
/// (`tag` and the span `name`) to look up; then `ptr` pointer levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TName {
    pub prim: u8,
    pub tag: u8,
    pub name: Span,
    pub ptr: u8,
    pub is_ref: bool,
}

pub const NO_TNAME: TName = TName {
    prim: P_DIE,
    tag: TG_NONE,
    name: NO_SPAN,
    ptr: 0,
    is_ref: false,
};

/// A compiled expression. Build one with `compile::Compiler`; evaluate it
/// any number of times with `eval`.
#[derive(Debug, Clone, Copy)]
pub struct Expr {
    /// The text (`src[..len]`), then names the compiler added.
    pub src: [u8; MAX_SRC],
    pub len: usize,
    /// Bytes of `src` in use.
    pub used: usize,
    pub lang: u8,
    pub nodes: [Node; MAX_NODES],
    pub n: usize,
    /// Identifiers (spans of `src`), their kinds (`IK_*`) and the types the
    /// caller gave for them when compiling (checked again at evaluation).
    pub idents: [Span; MAX_IDENTS],
    pub ident_kind: [u8; MAX_IDENTS],
    pub ident_ty: [TypeRef; MAX_IDENTS],
    pub nidents: usize,
    pub tnames: [TName; MAX_TNAMES],
    pub ntnames: usize,
    /// Parenthesised names that may be types, in parsing order, and the
    /// answers (bit i: candidate i is a type).
    pub cands: [Span; MAX_CANDS],
    pub ncands: usize,
    pub hints: u32,
    /// Checked: ready for `eval`.
    pub ready: bool,
    /// The name of the result's type when it is a pointer the DWARF does not
    /// spell (`&x`, a cast), for `show::text`: `name[..name_len]` and
    /// the pointer levels after it.
    pub name: [u8; 64],
    pub name_len: usize,
    pub name_ptrs: u8,
    /// The C++ standard-library objects of the expression (`Node::cx`).
    pub cxs: [Cx; MAX_CX],
    pub ncx: usize,
}

pub const NO_TYPEREF: TypeRef = TypeRef::Info(0);

/// Type name ids from this one on are candidates (`Expr::type_name`).
pub const CAND_BASE: u8 = 0x80;

impl Expr {
    /// The bytes of identifier `id` (empty if there is none).
    pub fn ident(&self, id: usize) -> &[u8] {
        if id >= self.nidents || id >= MAX_IDENTS {
            return &[];
        }
        span_bytes(&self.src, self.idents[id])
    }

    /// The name of type name `id` and its tag (`TG_*`): empty for a
    /// primitive type.
    /// Ids from `CAND_BASE` (0x80) on are names that may be types (asked
    /// before parsing): tag `TG_NONE`.
    pub fn type_name(&self, id: usize) -> (u8, &[u8]) {
        if id >= CAND_BASE as usize {
            return (TG_NONE, self.candidate(id - CAND_BASE as usize));
        }
        if id >= self.ntnames || id >= MAX_TNAMES {
            return (TG_NONE, &[]);
        }
        let t = self.tnames[id];
        (t.tag, span_bytes(&self.src, t.name))
    }

    fn candidate(&self, k: usize) -> &[u8] {
        if k >= self.ncands || k >= MAX_CANDS {
            return &[];
        }
        span_bytes(&self.src, self.cands[k])
    }

    /// The text of the expression.
    pub fn text(&self) -> &[u8] {
        let n = if self.len <= MAX_SRC {
            self.len
        } else {
            MAX_SRC
        };
        &self.src[..n]
    }

    /// The node holding the result (the last one).
    pub fn result(&self) -> Node {
        if self.n == 0 || self.n > MAX_NODES {
            return NO_NODE;
        }
        self.nodes[self.n - 1]
    }

    /// The C++ standard-library object node `nd` applies to (`NO_CX` for a
    /// built-in operator).
    pub fn cx_of(&self, nd: Node) -> Cx {
        let k = nd.cx as usize;
        if k == 0 || k > self.ncx || k > MAX_CX {
            return NO_CX;
        }
        self.cxs[k - 1]
    }
}

/// `s[span]`, clamped to `s`.
pub fn span_bytes(s: &[u8], sp: Span) -> &[u8] {
    let a = sp.start as usize;
    let b = sp.end as usize;
    if a <= b && b <= s.len() {
        &s[a..b]
    } else {
        &[]
    }
}

pub const EMPTY_EXPR: Expr = Expr {
    src: [0; MAX_SRC],
    len: 0,
    used: 0,
    lang: LANG_C,
    nodes: [NO_NODE; MAX_NODES],
    n: 0,
    idents: [NO_SPAN; MAX_IDENTS],
    ident_kind: [IK_NONE; MAX_IDENTS],
    ident_ty: [NO_TYPEREF; MAX_IDENTS],
    nidents: 0,
    tnames: [NO_TNAME; MAX_TNAMES],
    ntnames: 0,
    cands: [NO_SPAN; MAX_CANDS],
    ncands: 0,
    hints: 0,
    ready: false,
    name: [0; 64],
    name_len: 0,
    name_ptrs: 0,
    cxs: [NO_CX; MAX_CX],
    ncx: 0,
};
