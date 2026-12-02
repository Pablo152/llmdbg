//! Decoding one DWARF expression operation.
//!
//! `op_at(expr, off, enc)` decodes the operation starting at `off` and
//! returns it with the offset of the next one. The opcode itself is
//! `expr[off]`; `Op` keeps what the operation means (all constant forms are
//! `Const`, `DW_OP_regN` and `DW_OP_regx` are both `Reg`), so a caller that
//! needs the exact form (a disassembler) reads the opcode byte.
//!
//! Variable-length data (the bytes of `DW_OP_implicit_value`, the
//! sub-expression of `DW_OP_entry_value`, the constant of
//! `DW_OP_const_type`) is returned as an offset and a length into `expr`,
//! already checked to lie inside it.

use crate::consts::*;
use crate::{read, sleb, uint_at, uleb, Encoding, Error};

/// One decoded operation. Offsets (`usize`) are positions in the expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// `DW_OP_addr`: an address (not yet relocated).
    Addr(u64),
    Deref,
    /// `DW_OP_deref_size`: number of bytes.
    DerefSize(u8),
    XDeref,
    XDerefSize(u8),
    /// `DW_OP_litN`, `const1u`..`const8s`, `constu`, `consts`. Signed forms
    /// are sign-extended to 64 bits.
    Const(u64),
    Dup,
    Drop,
    Over,
    Pick(u8),
    Swap,
    Rot,
    Abs,
    And,
    Div,
    Minus,
    Mod,
    Mul,
    Neg,
    Not,
    Or,
    Plus,
    PlusUconst(u64),
    Shl,
    Shr,
    Shra,
    Xor,
    /// `DW_OP_bra`: signed byte offset from the end of this operation.
    Bra(i16),
    Eq,
    Ge,
    Gt,
    Le,
    Lt,
    Ne,
    /// `DW_OP_skip`: signed byte offset from the end of this operation.
    Skip(i16),
    /// `DW_OP_regN`, `DW_OP_regx`: DWARF register number.
    Reg(u64),
    /// `DW_OP_bregN`, `DW_OP_bregx`: register and offset.
    Breg(u64, i64),
    Fbreg(i64),
    /// `DW_OP_piece`: size in bytes.
    Piece(u64),
    /// `DW_OP_bit_piece`: size and offset in bits.
    BitPiece(u64, u64),
    Nop,
    PushObjectAddress,
    /// `DW_OP_call2`, `DW_OP_call4`: offset of a DIE from the start of the
    /// unit.
    CallUnit(u64),
    /// `DW_OP_call_ref`: offset of a DIE in `.debug_info`.
    CallRef(u64),
    /// `DW_OP_form_tls_address`, `DW_OP_GNU_push_tls_address`.
    FormTlsAddress,
    CallFrameCfa,
    /// `DW_OP_implicit_value`: offset and length of the value bytes.
    ImplicitValue(usize, usize),
    StackValue,
    /// `DW_OP_implicit_pointer`, `DW_OP_GNU_implicit_pointer`: `.debug_info`
    /// offset of the DIE and byte offset into its value.
    ImplicitPointer(u64, i64),
    /// `DW_OP_addrx`, `DW_OP_GNU_addr_index`: index into `.debug_addr`.
    Addrx(u64),
    /// `DW_OP_constx`, `DW_OP_GNU_const_index`: index into `.debug_addr`.
    Constx(u64),
    /// `DW_OP_entry_value`, `DW_OP_GNU_entry_value`: offset and length of the
    /// sub-expression.
    EntryValue(usize, usize),
    /// `DW_OP_const_type`, `DW_OP_GNU_const_type`: unit offset of the base
    /// type, offset and length of the constant bytes.
    ConstType(u64, usize, u8),
    /// `DW_OP_regval_type`, `DW_OP_GNU_regval_type`: register, base type.
    RegvalType(u64, u64),
    /// `DW_OP_deref_type`, `DW_OP_GNU_deref_type`: size, base type.
    DerefType(u8, u64),
    /// `DW_OP_xderef_type`: size, base type.
    XDerefType(u8, u64),
    /// `DW_OP_convert`, `DW_OP_GNU_convert`: base type (0: generic).
    Convert(u64),
    /// `DW_OP_reinterpret`, `DW_OP_GNU_reinterpret`: base type (0: generic).
    Reinterpret(u64),
    /// `DW_OP_GNU_parameter_ref`: unit offset of a formal parameter DIE.
    ParameterRef(u64),
    /// `DW_OP_GNU_variable_value`: `.debug_info` offset of a variable DIE.
    VariableValue(u64),
    /// `DW_OP_GNU_uninit`: the value is not initialised yet.
    Uninit,
    /// `DW_OP_GNU_encoded_addr`: pointer encoding and the address read.
    EncodedAddr(u8, u64),
    /// `DW_OP_WASM_location`: kind and index. Decoded, not evaluated.
    WasmLocation(u8, u64),
    /// `DW_OP_LLVM_user` with a known sub-opcode (only `DW_OP_LLVM_nop`).
    LlvmUser(u64),
    /// `DW_OP_PGI_omp_thread_num`. Decoded, not evaluated.
    OmpThreadNum,
}

/// Reads one byte; returns it and the offset after it.
fn byte(expr: &[u8], off: usize) -> Result<(u8, usize), Error> {
    let b = read::u8_at(expr, off)?;
    Ok((b, off + 1))
}

/// Reads a signed 16-bit branch offset.
fn branch(expr: &[u8], off: usize) -> Result<(i16, usize), Error> {
    let v = read::u16_le(expr, off)?;
    Ok((v as i16, off + 2))
}

/// Sign-extends the low `size` bytes of `v` (size 1, 2, 4 or 8).
fn sext_bytes(v: u64, size: u8) -> u64 {
    if size == 1 {
        v as u8 as i8 as i64 as u64
    } else if size == 2 {
        v as u16 as i16 as i64 as u64
    } else if size == 4 {
        v as u32 as i32 as i64 as u64
    } else {
        v
    }
}

/// A fixed-size constant operand, sign-extended if `signed`.
fn fixed_const(expr: &[u8], off: usize, size: u8, signed: bool) -> Result<(Op, usize), Error> {
    let (v, p) = uint_at(expr, off, size)?;
    if signed {
        Ok((Op::Const(sext_bytes(v, size)), p))
    } else {
        Ok((Op::Const(v), p))
    }
}

/// A ULEB128 length followed by that many bytes: offset, length, end.
fn block(expr: &[u8], off: usize) -> Result<(usize, usize, usize), Error> {
    let (n, p) = uleb(expr, off)?;
    let len = match read::usize_from_u64(n) {
        Ok(x) => x,
        Err(_) => return Err(Error::Truncated),
    };
    let end = read::range_end(expr, p, len)?;
    Ok((p, len, end))
}

/// Decodes the operation at `off` in `expr`. Returns the operation and the
/// offset of the next one, which is always greater than `off`.
pub fn op_at(expr: &[u8], off: usize, enc: Encoding) -> Result<(Op, usize), Error> {
    if !enc.is_valid() {
        return Err(Error::BadEncoding);
    }
    let (code, p) = byte(expr, off)?;
    if code >= DW_OP_lit0 && code <= DW_OP_lit31 {
        return Ok((Op::Const((code - DW_OP_lit0) as u64), p));
    }
    if code >= DW_OP_reg0 && code <= DW_OP_reg31 {
        return Ok((Op::Reg((code - DW_OP_reg0) as u64), p));
    }
    if code >= DW_OP_breg0 && code <= DW_OP_breg31 {
        let (o, q) = sleb(expr, p)?;
        return Ok((Op::Breg((code - DW_OP_breg0) as u64, o), q));
    }
    decode_other(expr, code, p, enc)
}

/// `op_at` for the opcodes outside the literal and register ranges; `p` is
/// the offset after the opcode.
fn decode_other(expr: &[u8], code: u8, p: usize, enc: Encoding) -> Result<(Op, usize), Error> {
    match code {
        DW_OP_addr => {
            let (a, q) = uint_at(expr, p, enc.address_size)?;
            Ok((Op::Addr(a), q))
        }
        DW_OP_deref => Ok((Op::Deref, p)),
        DW_OP_const1u => fixed_const(expr, p, 1, false),
        DW_OP_const1s => fixed_const(expr, p, 1, true),
        DW_OP_const2u => fixed_const(expr, p, 2, false),
        DW_OP_const2s => fixed_const(expr, p, 2, true),
        DW_OP_const4u => fixed_const(expr, p, 4, false),
        DW_OP_const4s => fixed_const(expr, p, 4, true),
        DW_OP_const8u => fixed_const(expr, p, 8, false),
        DW_OP_const8s => fixed_const(expr, p, 8, true),
        DW_OP_constu => {
            let (v, q) = uleb(expr, p)?;
            Ok((Op::Const(v), q))
        }
        DW_OP_consts => {
            let (v, q) = sleb(expr, p)?;
            Ok((Op::Const(v as u64), q))
        }
        DW_OP_dup => Ok((Op::Dup, p)),
        DW_OP_drop => Ok((Op::Drop, p)),
        DW_OP_over => Ok((Op::Over, p)),
        DW_OP_pick => {
            let (i, q) = byte(expr, p)?;
            Ok((Op::Pick(i), q))
        }
        DW_OP_swap => Ok((Op::Swap, p)),
        DW_OP_rot => Ok((Op::Rot, p)),
        DW_OP_xderef => Ok((Op::XDeref, p)),
        DW_OP_abs => Ok((Op::Abs, p)),
        DW_OP_and => Ok((Op::And, p)),
        DW_OP_div => Ok((Op::Div, p)),
        DW_OP_minus => Ok((Op::Minus, p)),
        DW_OP_mod => Ok((Op::Mod, p)),
        DW_OP_mul => Ok((Op::Mul, p)),
        DW_OP_neg => Ok((Op::Neg, p)),
        DW_OP_not => Ok((Op::Not, p)),
        DW_OP_or => Ok((Op::Or, p)),
        DW_OP_plus => Ok((Op::Plus, p)),
        DW_OP_plus_uconst => {
            let (v, q) = uleb(expr, p)?;
            Ok((Op::PlusUconst(v), q))
        }
        DW_OP_shl => Ok((Op::Shl, p)),
        DW_OP_shr => Ok((Op::Shr, p)),
        DW_OP_shra => Ok((Op::Shra, p)),
        DW_OP_xor => Ok((Op::Xor, p)),
        DW_OP_bra => {
            let (o, q) = branch(expr, p)?;
            Ok((Op::Bra(o), q))
        }
        DW_OP_eq => Ok((Op::Eq, p)),
        DW_OP_ge => Ok((Op::Ge, p)),
        DW_OP_gt => Ok((Op::Gt, p)),
        DW_OP_le => Ok((Op::Le, p)),
        DW_OP_lt => Ok((Op::Lt, p)),
        DW_OP_ne => Ok((Op::Ne, p)),
        DW_OP_skip => {
            let (o, q) = branch(expr, p)?;
            Ok((Op::Skip(o), q))
        }
        _ => decode_rest(expr, code, p, enc),
    }
}

/// The opcodes from `DW_OP_regx` on (DWARF 2 to 5 and vendor extensions).
fn decode_rest(expr: &[u8], code: u8, p: usize, enc: Encoding) -> Result<(Op, usize), Error> {
    match code {
        DW_OP_regx => {
            let (r, q) = uleb(expr, p)?;
            Ok((Op::Reg(r), q))
        }
        DW_OP_fbreg => {
            let (o, q) = sleb(expr, p)?;
            Ok((Op::Fbreg(o), q))
        }
        DW_OP_bregx => {
            let (r, q) = uleb(expr, p)?;
            let (o, s) = sleb(expr, q)?;
            Ok((Op::Breg(r, o), s))
        }
        DW_OP_piece => {
            let (n, q) = uleb(expr, p)?;
            Ok((Op::Piece(n), q))
        }
        DW_OP_deref_size => {
            let (n, q) = byte(expr, p)?;
            Ok((Op::DerefSize(n), q))
        }
        DW_OP_xderef_size => {
            let (n, q) = byte(expr, p)?;
            Ok((Op::XDerefSize(n), q))
        }
        DW_OP_nop => Ok((Op::Nop, p)),
        DW_OP_push_object_address => Ok((Op::PushObjectAddress, p)),
        DW_OP_call2 => {
            let (d, q) = uint_at(expr, p, 2)?;
            Ok((Op::CallUnit(d), q))
        }
        DW_OP_call4 => {
            let (d, q) = uint_at(expr, p, 4)?;
            Ok((Op::CallUnit(d), q))
        }
        DW_OP_call_ref => {
            let (d, q) = uint_at(expr, p, enc.ref_size())?;
            Ok((Op::CallRef(d), q))
        }
        DW_OP_form_tls_address | DW_OP_GNU_push_tls_address => Ok((Op::FormTlsAddress, p)),
        DW_OP_call_frame_cfa => Ok((Op::CallFrameCfa, p)),
        DW_OP_bit_piece => {
            let (n, q) = uleb(expr, p)?;
            let (o, s) = uleb(expr, q)?;
            Ok((Op::BitPiece(n, o), s))
        }
        DW_OP_implicit_value => {
            let (o, n, end) = block(expr, p)?;
            Ok((Op::ImplicitValue(o, n), end))
        }
        DW_OP_stack_value => Ok((Op::StackValue, p)),
        DW_OP_implicit_pointer | DW_OP_GNU_implicit_pointer => {
            let (d, q) = uint_at(expr, p, enc.ref_size())?;
            let (o, s) = sleb(expr, q)?;
            Ok((Op::ImplicitPointer(d, o), s))
        }
        DW_OP_addrx | DW_OP_GNU_addr_index => {
            let (i, q) = uleb(expr, p)?;
            Ok((Op::Addrx(i), q))
        }
        DW_OP_constx | DW_OP_GNU_const_index => {
            let (i, q) = uleb(expr, p)?;
            Ok((Op::Constx(i), q))
        }
        DW_OP_entry_value | DW_OP_GNU_entry_value => {
            let (o, n, end) = block(expr, p)?;
            Ok((Op::EntryValue(o, n), end))
        }
        _ => decode_typed(expr, code, p, enc),
    }
}

/// Typed-stack operations and the remaining vendor extensions.
fn decode_typed(expr: &[u8], code: u8, p: usize, enc: Encoding) -> Result<(Op, usize), Error> {
    match code {
        DW_OP_const_type | DW_OP_GNU_const_type => {
            let (t, q) = uleb(expr, p)?;
            let (n, r) = byte(expr, q)?;
            let end = read::range_end(expr, r, n as usize)?;
            Ok((Op::ConstType(t, r, n), end))
        }
        DW_OP_regval_type | DW_OP_GNU_regval_type => {
            let (reg, q) = uleb(expr, p)?;
            let (t, s) = uleb(expr, q)?;
            Ok((Op::RegvalType(reg, t), s))
        }
        DW_OP_deref_type | DW_OP_GNU_deref_type => {
            let (n, q) = byte(expr, p)?;
            let (t, s) = uleb(expr, q)?;
            Ok((Op::DerefType(n, t), s))
        }
        DW_OP_xderef_type => {
            let (n, q) = byte(expr, p)?;
            let (t, s) = uleb(expr, q)?;
            Ok((Op::XDerefType(n, t), s))
        }
        DW_OP_convert | DW_OP_GNU_convert => {
            let (t, q) = uleb(expr, p)?;
            Ok((Op::Convert(t), q))
        }
        DW_OP_reinterpret | DW_OP_GNU_reinterpret => {
            let (t, q) = uleb(expr, p)?;
            Ok((Op::Reinterpret(t), q))
        }
        DW_OP_GNU_parameter_ref => {
            let (d, q) = uint_at(expr, p, 4)?;
            Ok((Op::ParameterRef(d), q))
        }
        DW_OP_GNU_variable_value => {
            let (d, q) = uint_at(expr, p, enc.ref_size())?;
            Ok((Op::VariableValue(d), q))
        }
        DW_OP_GNU_uninit => Ok((Op::Uninit, p)),
        DW_OP_GNU_encoded_addr => encoded_addr(expr, p, enc),
        DW_OP_WASM_location => {
            let (kind, q) = byte(expr, p)?;
            if kind == DW_OP_WASM_global_u32 {
                let (i, s) = uint_at(expr, q, 4)?;
                Ok((Op::WasmLocation(kind, i), s))
            } else {
                let (i, s) = uleb(expr, q)?;
                Ok((Op::WasmLocation(kind, i), s))
            }
        }
        DW_OP_LLVM_user => {
            let (sub, q) = uleb(expr, p)?;
            if sub == DW_OP_LLVM_nop {
                Ok((Op::LlvmUser(sub), q))
            } else {
                Err(Error::UnknownOpcode(code))
            }
        }
        DW_OP_PGI_omp_thread_num => Ok((Op::OmpThreadNum, p)),
        _ => Err(Error::UnknownOpcode(code)),
    }
}

/// `DW_OP_GNU_encoded_addr`: a `DW_EH_PE` encoding byte, then the address.
/// Only the absolute encodings have a known length here.
fn encoded_addr(expr: &[u8], p: usize, enc: Encoding) -> Result<(Op, usize), Error> {
    let (e, q) = byte(expr, p)?;
    if e == DW_EH_PE_absptr {
        let (a, s) = uint_at(expr, q, enc.address_size)?;
        Ok((Op::EncodedAddr(e, a), s))
    } else if e == DW_EH_PE_udata2 || e == DW_EH_PE_sdata2 {
        let (a, s) = uint_at(expr, q, 2)?;
        Ok((Op::EncodedAddr(e, a), s))
    } else if e == DW_EH_PE_udata4 || e == DW_EH_PE_sdata4 {
        let (a, s) = uint_at(expr, q, 4)?;
        Ok((Op::EncodedAddr(e, a), s))
    } else if e == DW_EH_PE_udata8 || e == DW_EH_PE_sdata8 {
        let (a, s) = uint_at(expr, q, 8)?;
        Ok((Op::EncodedAddr(e, a), s))
    } else {
        Err(Error::UnknownOpcode(DW_OP_GNU_encoded_addr))
    }
}
