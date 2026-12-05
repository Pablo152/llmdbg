//! Primitive types and the C conversion rules on type classes.

use crate::consts::*;
use crate::expr::*;
use ldb_fmt::consts::{
    DW_ATE_boolean, DW_ATE_float, DW_ATE_signed, DW_ATE_signed_char, DW_ATE_unsigned,
    DW_ATE_unsigned_char, DW_ATE_UTF,
};
use ldb_fmt::float::{FF_BINARY32, FF_BINARY64, FF_X87};
use ldb_fmt::ty::{CK_CHAR, CK_NONE, CK_UTF16, CK_UTF32, CK_WCHAR};

fn int_cls(size: u64, signed: bool, enc: u8, ck: u8) -> Cls {
    let mut c = NO_CLS;
    c.kind = K_INT;
    c.size = size;
    c.has_size = true;
    c.signed = signed;
    c.enc = enc;
    c.ck = ck;
    c
}

fn float_cls(size: u64, fmt: u8) -> Cls {
    let mut c = NO_CLS;
    c.kind = K_FLOAT;
    c.size = size;
    c.has_size = true;
    c.signed = true;
    c.enc = DW_ATE_float;
    c.fmt = fmt;
    c
}

fn plain_cls(kind: u8, size: u64) -> Cls {
    let mut c = NO_CLS;
    c.kind = kind;
    c.size = size;
    c.has_size = true;
    c
}

/// The class of primitive `p` (no pointer levels).
pub fn prim_cls(p: u8) -> Cls {
    match p {
        P_VOID => plain_cls(K_VOID, 1),
        P_BOOL => {
            let mut c = plain_cls(K_BOOL, 1);
            c.enc = DW_ATE_boolean;
            c
        }
        P_CHAR | P_SCHAR => int_cls(1, true, DW_ATE_signed_char, CK_CHAR),
        P_UCHAR => int_cls(1, false, DW_ATE_unsigned_char, CK_CHAR),
        P_SHORT => int_cls(2, true, DW_ATE_signed, CK_NONE),
        P_USHORT => int_cls(2, false, DW_ATE_unsigned, CK_NONE),
        P_INT | P_EFLAGS => int_cls(4, true, DW_ATE_signed, CK_NONE),
        P_UINT => int_cls(4, false, DW_ATE_unsigned, CK_NONE),
        P_LONG | P_LLONG => int_cls(8, true, DW_ATE_signed, CK_NONE),
        P_ULONG | P_ULLONG => int_cls(8, false, DW_ATE_unsigned, CK_NONE),
        _ => prim_cls_more(p),
    }
}

fn prim_cls_more(p: u8) -> Cls {
    match p {
        P_FLOAT => float_cls(4, FF_BINARY32),
        P_DOUBLE => float_cls(8, FF_BINARY64),
        P_LDOUBLE => float_cls(16, FF_X87),
        P_FUNC => plain_cls(K_FUNC, 1),
        P_WCHAR => int_cls(4, true, DW_ATE_signed, CK_WCHAR),
        P_CHAR16 => int_cls(2, false, DW_ATE_UTF, CK_UTF16),
        P_CHAR32 => int_cls(4, false, DW_ATE_UTF, CK_UTF32),
        _ => plain_cls(K_OTHER, 0),
    }
}

/// The class of a pointer to `target` whose size is `tsize` (if known).
pub fn ptr_cls(target: Ty, tsize: u64, has_tsize: bool) -> Cls {
    let mut c = plain_cls(K_PTR, 8);
    c.target = target;
    c.tsize = tsize;
    c.has_tsize = has_tsize;
    c
}

/// The type one pointer level above `t`; `None` past 250 levels.
pub fn pointer_to(t: Ty) -> Option<Ty> {
    if t.ptr >= 250 {
        return None;
    }
    let mut r = t;
    r.ptr = t.ptr + 1;
    Some(r)
}

/// True for the classes arithmetic works on as integers.
pub fn is_integral(c: Cls) -> bool {
    c.kind == K_INT || c.kind == K_BOOL
}

/// True for values `!`, `&&`, `||`, `?:` can test.
pub fn is_scalar(c: Cls) -> bool {
    c.kind == K_INT
        || c.kind == K_BOOL
        || c.kind == K_FLOAT
        || c.kind == K_PTR
        || c.kind == K_ARRAY
        || c.kind == K_FUNC
}

/// True for pointers after decay (arrays and functions decay).
pub fn is_pointerish(c: Cls) -> bool {
    c.kind == K_PTR || c.kind == K_ARRAY || c.kind == K_FUNC
}

/// The integer type `len` bytes wide (4 or 8), signed or not.
pub fn prim_for(len: u64, unsigned: bool) -> u8 {
    if len <= 4 {
        if unsigned {
            P_UINT
        } else {
            P_INT
        }
    } else if unsigned {
        P_ULONG
    } else {
        P_LONG
    }
}

/// Size and signedness after the integer promotions.
pub fn promoted(c: Cls) -> (u64, bool) {
    if c.size < 4 {
        (4, true)
    } else {
        (c.size, c.signed)
    }
}

/// The type of a unary arithmetic result on `c` (`-`, `+`, `~`).
pub fn promote1(c: Cls) -> u8 {
    let (len, signed) = promoted(c);
    prim_for(len, !signed)
}

/// The common type of two integer operands (the usual arithmetic
/// conversions, as gdb's `binop_promote` for C on LP64).
pub fn common_int(a: Cls, b: Cls) -> u8 {
    let (la, sa) = promoted(a);
    let (lb, sb) = promoted(b);
    if la > lb {
        return prim_for(la, !sa);
    }
    if lb > la {
        return prim_for(lb, !sb);
    }
    prim_for(la, !sa || !sb)
}

/// The float format two operands are compared in (one of them is a float).
pub fn common_float(a: Cls, b: Cls) -> u8 {
    if a.kind != K_FLOAT {
        return b.fmt;
    }
    if b.kind != K_FLOAT {
        return a.fmt;
    }
    if b.size > a.size {
        b.fmt
    } else {
        a.fmt
    }
}

/// True if an integer class is wider than the 64 bits arithmetic handles.
pub fn too_wide(c: Cls) -> bool {
    is_integral(c) && c.size > 8
}

/// The result type of comparisons and logical operators.
pub fn truth_prim(lang: u8) -> u8 {
    if lang == LANG_CXX {
        P_BOOL
    } else {
        P_INT
    }
}

/// The type of a register of kind `RG_*`.
pub fn reg_ty(kind: u8) -> Ty {
    match kind {
        RG_INT => prim_ty(P_INT),
        RG_FLAGS => prim_ty(P_EFLAGS),
        RG_CODE => {
            let mut t = prim_ty(P_FUNC);
            t.ptr = 1;
            t
        }
        RG_DATA => {
            let mut t = prim_ty(P_VOID);
            t.ptr = 1;
            t
        }
        _ => prim_ty(P_LONG),
    }
}

/// Fixed-width and size typedef names a program may use in a cast without
/// having them in its DWARF: the primitive they stand for, `P_DIE` if none.
pub fn std_typedef(n: &[u8]) -> u8 {
    match n.len() {
        6 => std6(n),
        7 => std7(n),
        8 => std8(n),
        9 => std9(n),
        _ => 0,
    }
}

fn std6(n: &[u8]) -> u8 {
    if crate::lex::word_is(n, b"int8_t") {
        P_SCHAR
    } else if crate::lex::word_is(n, b"size_t") {
        P_ULONG
    } else {
        P_DIE
    }
}

fn std7(n: &[u8]) -> u8 {
    if crate::lex::word_is(n, b"uint8_t") {
        P_UCHAR
    } else if crate::lex::word_is(n, b"int16_t") {
        P_SHORT
    } else if crate::lex::word_is(n, b"int32_t") {
        P_INT
    } else if crate::lex::word_is(n, b"int64_t") {
        P_LONG
    } else if crate::lex::word_is(n, b"ssize_t") {
        P_LONG
    } else {
        P_DIE
    }
}

fn std8(n: &[u8]) -> u8 {
    if crate::lex::word_is(n, b"uint16_t") {
        P_USHORT
    } else if crate::lex::word_is(n, b"uint32_t") {
        P_UINT
    } else if crate::lex::word_is(n, b"uint64_t") {
        P_ULONG
    } else if crate::lex::word_is(n, b"intptr_t") {
        P_LONG
    } else {
        P_DIE
    }
}

fn std9(n: &[u8]) -> u8 {
    if crate::lex::word_is(n, b"uintptr_t") {
        P_ULONG
    } else if crate::lex::word_is(n, b"ptrdiff_t") {
        P_LONG
    } else {
        P_DIE
    }
}
