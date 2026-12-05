//! Limits, codes of tokens, nodes, primitive types, type classes and
//! registers.

// ---------------------------------------------------------------------------
// Limits

/// Bytes of the expression buffer (`Expr::src`): the text plus room for
/// names the compiler adds (`this`).
pub const MAX_SRC: usize = 448;
/// The longest expression text accepted.
pub const MAX_TEXT: usize = 432;
/// Nodes of a compiled expression.
pub const MAX_NODES: usize = 160;
/// Depth of the value stack (and of the type stack of the checker).
pub const MAX_STACK: usize = 16;
/// Depth of the parser's operator stack.
pub const MAX_OPS: usize = 32;
/// Distinct identifiers of one expression (plus the implicit `this`).
pub const MAX_IDENTS: usize = 16;
/// Type names of one expression (casts, `sizeof(type)`).
pub const MAX_TNAMES: usize = 8;
/// Parenthesised names that may be types (`(T)-x`, `sizeof(T)`), asked
/// about before parsing.
pub const MAX_CANDS: usize = 8;
/// Bytes of a value that is not in memory (a register, a constant, pieces).
pub const MAX_IMM: usize = 64;
/// Bytes read from memory for one scalar (`long double` and bit fields).
pub const MAX_READ: usize = 16;
/// Structures waiting in a member search (anonymous members, base classes).
pub const MAX_QUEUE: usize = 16;
/// Structures a member search reads at most.
pub const MAX_SEARCH: u32 = 64;
/// Typedef, qualifier and array hops followed for one type.
pub const MAX_HOPS: u32 = 64;
/// C++ standard-library operations (`v[i]`, `*p`, `p->m` on a container
/// or smart pointer) of one expression.
pub const MAX_CX: usize = 8;
/// Steps of one compilation or evaluation, at most (a safety net: both end
/// far earlier).
pub const MAX_STEPS: u64 = 1_000_000;

// ---------------------------------------------------------------------------
// Languages

pub const LANG_C: u8 = 0;
pub const LANG_CXX: u8 = 1;

// ---------------------------------------------------------------------------
// Tokens

pub const T_EOF: u8 = 0;
pub const T_IDENT: u8 = 1;
pub const T_INT: u8 = 2;
pub const T_FLOAT: u8 = 3;
pub const T_CHAR: u8 = 4;
pub const T_STR: u8 = 5;
pub const T_REG: u8 = 6;
pub const T_OP: u8 = 7;
pub const T_KW: u8 = 8;

// Operator tokens (`Token::v` of `T_OP`).
pub const TO_PLUS: u64 = 1;
pub const TO_MINUS: u64 = 2;
pub const TO_STAR: u64 = 3;
pub const TO_SLASH: u64 = 4;
pub const TO_PCT: u64 = 5;
pub const TO_SHL: u64 = 6;
pub const TO_SHR: u64 = 7;
pub const TO_LT: u64 = 8;
pub const TO_GT: u64 = 9;
pub const TO_LE: u64 = 10;
pub const TO_GE: u64 = 11;
pub const TO_EQ: u64 = 12;
pub const TO_NE: u64 = 13;
pub const TO_AMP: u64 = 14;
pub const TO_PIPE: u64 = 15;
pub const TO_CARET: u64 = 16;
pub const TO_LAND: u64 = 17;
pub const TO_LOR: u64 = 18;
pub const TO_NOT: u64 = 19;
pub const TO_TILDE: u64 = 20;
pub const TO_QUEST: u64 = 21;
pub const TO_COLON: u64 = 22;
pub const TO_DOT: u64 = 23;
pub const TO_ARROW: u64 = 24;
pub const TO_LBRACK: u64 = 25;
pub const TO_RBRACK: u64 = 26;
pub const TO_LPAREN: u64 = 27;
pub const TO_RPAREN: u64 = 28;
pub const TO_COMMA: u64 = 29;
pub const TO_AT: u64 = 30;
/// `=` and the compound assignments.
pub const TO_ASSIGN: u64 = 31;
pub const TO_INC: u64 = 32;
pub const TO_DEC: u64 = 33;
/// `.*` and `->*`.
pub const TO_MEMPTR: u64 = 34;

// Keywords (`Token::v` of `T_KW`).
pub const KW_SIZEOF: u64 = 1;
pub const KW_STRUCT: u64 = 2;
pub const KW_UNION: u64 = 3;
pub const KW_ENUM: u64 = 4;
pub const KW_CLASS: u64 = 5;
pub const KW_CONST: u64 = 6;
pub const KW_VOLATILE: u64 = 7;
pub const KW_RESTRICT: u64 = 8;
pub const KW_UNSIGNED: u64 = 9;
pub const KW_SIGNED: u64 = 10;
pub const KW_INT: u64 = 11;
pub const KW_CHAR: u64 = 12;
pub const KW_SHORT: u64 = 13;
pub const KW_LONG: u64 = 14;
pub const KW_FLOAT: u64 = 15;
pub const KW_DOUBLE: u64 = 16;
pub const KW_VOID: u64 = 17;
pub const KW_BOOL: u64 = 18;
pub const KW_TRUE: u64 = 19;
pub const KW_FALSE: u64 = 20;
pub const KW_NULLPTR: u64 = 21;
pub const KW_WCHAR: u64 = 22;
pub const KW_CHAR16: u64 = 23;
pub const KW_CHAR32: u64 = 24;
pub const KW_STATIC_CAST: u64 = 25;
pub const KW_REINTERPRET_CAST: u64 = 26;
pub const KW_CONST_CAST: u64 = 27;
pub const KW_DYNAMIC_CAST: u64 = 28;

// Float literal suffixes (`Token::v` of `T_FLOAT`).
pub const FS_DOUBLE: u64 = 0;
pub const FS_FLOAT: u64 = 1;
pub const FS_LONG: u64 = 2;

// ---------------------------------------------------------------------------
// Nodes (`Node::op`), in postfix order

pub const N_NONE: u8 = 0;
/// Integer, character or boolean constant: `a` is the value.
pub const N_NUM: u8 = 1;
/// Floating-point literal: the text is the node's span, `a` the suffix;
/// the checker stores the bits in `a` (low) and `b` (high).
pub const N_FLOAT: u8 = 2;
pub const N_STR: u8 = 3;
/// Identifier `a` (`Expr::ident`).
pub const N_IDENT: u8 = 4;
/// Register: `a` the DWARF number, `b` the kind (`RG_*`).
pub const N_REG: u8 = 5;
/// `nullptr`.
pub const N_NULL: u8 = 6;
/// `sizeof(type)`: `a` the type name.
pub const N_SIZEOF_T: u8 = 7;
pub const N_NEG: u8 = 10;
pub const N_POS: u8 = 11;
pub const N_NOT: u8 = 12;
pub const N_BITNOT: u8 = 13;
pub const N_DEREF: u8 = 14;
pub const N_ADDR: u8 = 15;
/// Cast to type name `a`.
pub const N_CAST: u8 = 16;
/// Start of `sizeof expr`: `a` is the index of its `N_SIZEOF_E` (the
/// operand is checked, never evaluated).
pub const N_SIZEOF_B: u8 = 17;
pub const N_SIZEOF_E: u8 = 18;
/// `.name` / `->name`: `a` is the name's start, `b` its end.
pub const N_MEMBER: u8 = 19;
pub const N_ARROW: u8 = 20;
pub const N_MUL: u8 = 30;
pub const N_DIV: u8 = 31;
pub const N_MOD: u8 = 32;
pub const N_ADD: u8 = 33;
pub const N_SUB: u8 = 34;
pub const N_SHL: u8 = 35;
pub const N_SHR: u8 = 36;
pub const N_LT: u8 = 37;
pub const N_GT: u8 = 38;
pub const N_LE: u8 = 39;
pub const N_GE: u8 = 40;
pub const N_EQ: u8 = 41;
pub const N_NE: u8 = 42;
pub const N_BAND: u8 = 43;
pub const N_BXOR: u8 = 44;
pub const N_BOR: u8 = 45;
/// gdb's artificial array `x@n`.
pub const N_AT: u8 = 46;
pub const N_INDEX: u8 = 47;
/// `a && b`: after `a`, `N_LAND_B` jumps to node `a` (past `N_LAND_E`)
/// with 0 if `a` is false.
pub const N_LAND_B: u8 = 50;
pub const N_LAND_E: u8 = 51;
pub const N_LOR_B: u8 = 52;
pub const N_LOR_E: u8 = 53;
/// `c ? x : y`: `N_COND` jumps to node `a` (past `N_ELSE`) if `c` is false;
/// `N_ELSE` (end of `x`) jumps to node `a` (past `N_ENDIF`); `N_ENDIF`'s
/// `b` is the index of its `N_ELSE`.
pub const N_COND: u8 = 54;
pub const N_ELSE: u8 = 55;
pub const N_ENDIF: u8 = 56;

// Parser-only operator stack entries.
pub const O_LPAREN: u8 = 60;
pub const O_LBRACK: u8 = 61;
pub const O_QMARK: u8 = 62;
pub const O_COLON: u8 = 63;
pub const O_SIZEOF: u8 = 64;
pub const O_CAST: u8 = 65;

// Node flags (`Node::flags`).
/// The value designates an object (it has an address if in memory).
pub const NF_LVALUE: u8 = 0x1;
/// The node's own value is a C++ reference: its referent is used (the
/// node's type is the referent's).
pub const NF_REFDEREF: u8 = 0x2;
/// `N_INDEX`/`N_ADD`: the pointer is the right operand.
pub const NF_SWAP: u8 = 0x4;
/// `N_IDENT`: a member of `*this` (`k` its offset).
pub const NF_THIS: u8 = 0x8;
/// `N_IDENT`: a constant (`b` its value): an enumerator or `NULL`.
pub const NF_CONST: u8 = 0x10;
/// The value is a bit field (`bit_off`, `bit_size`).
pub const NF_BITS: u8 = 0x20;

// ---------------------------------------------------------------------------
// Primitive types (`Ty::prim`): C types the expression makes up itself

/// Not a primitive: the type is the DIE `Ty::die`.
pub const P_DIE: u8 = 0;
pub const P_VOID: u8 = 1;
pub const P_BOOL: u8 = 2;
pub const P_CHAR: u8 = 3;
pub const P_SCHAR: u8 = 4;
pub const P_UCHAR: u8 = 5;
pub const P_SHORT: u8 = 6;
pub const P_USHORT: u8 = 7;
pub const P_INT: u8 = 8;
pub const P_UINT: u8 = 9;
pub const P_LONG: u8 = 10;
pub const P_ULONG: u8 = 11;
pub const P_LLONG: u8 = 12;
pub const P_ULLONG: u8 = 13;
pub const P_FLOAT: u8 = 14;
pub const P_DOUBLE: u8 = 15;
pub const P_LDOUBLE: u8 = 16;
/// A function of unknown type (`$pc` points to one; a function name).
pub const P_FUNC: u8 = 17;
pub const P_WCHAR: u8 = 18;
pub const P_CHAR16: u8 = 19;
pub const P_CHAR32: u8 = 20;
/// gdb's `$eflags` (an `int`).
pub const P_EFLAGS: u8 = 21;

// ---------------------------------------------------------------------------
// Type classes (`Cls::kind`)

pub const K_NONE: u8 = 0;
pub const K_VOID: u8 = 1;
/// Integers, characters and enumerations.
pub const K_INT: u8 = 2;
pub const K_BOOL: u8 = 3;
pub const K_FLOAT: u8 = 4;
pub const K_PTR: u8 = 5;
pub const K_ARRAY: u8 = 6;
pub const K_RECORD: u8 = 7;
pub const K_FUNC: u8 = 8;
/// C++ reference (`&`, `&&`).
pub const K_REF: u8 = 9;
/// Something the expression language does not handle (pointer to member,
/// complex numbers, ...).
pub const K_OTHER: u8 = 10;

// ---------------------------------------------------------------------------
// Binary operation kinds (`Node::opk`)

pub const OK_NONE: u8 = 0;
/// Integers converted to (`op_size`, `op_signed`).
pub const OK_INT: u8 = 1;
/// Floats compared in format `op_size` (`FF_*`).
pub const OK_FLOAT: u8 = 2;
/// Pointer and integer (`NF_SWAP` if the pointer is on the right); `k` the
/// scale.
pub const OK_PTR_INT: u8 = 3;
/// Two pointers (difference or comparison); `k` the scale.
pub const OK_PTR_PTR: u8 = 4;

// ---------------------------------------------------------------------------
// Registers: DWARF numbers for x86-64, plus a few of gdb's names.

pub const REG_RAX: u64 = 0;
pub const REG_RDX: u64 = 1;
pub const REG_RCX: u64 = 2;
pub const REG_RBX: u64 = 3;
pub const REG_RSI: u64 = 4;
pub const REG_RDI: u64 = 5;
pub const REG_RBP: u64 = 6;
pub const REG_RSP: u64 = 7;
pub const REG_RIP: u64 = 16;
pub const REG_EFLAGS: u64 = 49;
pub const REG_FS_BASE: u64 = 58;
pub const REG_GS_BASE: u64 = 59;
/// `orig_rax` has no DWARF number.
pub const REG_ORIG_RAX: u64 = 0x1000;

/// Register kinds (`Token::p` of `T_REG`, `Node::b` of `N_REG`): the type
/// the register has in an expression, as in gdb.
/// A 64-bit general register: `long`.
pub const RG_LONG: u8 = 1;
/// The low 32 bits of a general register (`$eax`): `int`.
pub const RG_INT: u8 = 2;
/// `$pc`, `$rip`: `void (*)()`.
pub const RG_CODE: u8 = 3;
/// `$sp`, `$fp`, `$rsp`, `$rbp`: `void *`.
pub const RG_DATA: u8 = 4;
/// `$eflags`: `int`.
pub const RG_FLAGS: u8 = 5;

// ---------------------------------------------------------------------------
// Type name tags (`TName::tag`)

pub const TG_NONE: u8 = 0;
pub const TG_STRUCT: u8 = 1;
pub const TG_UNION: u8 = 2;
pub const TG_ENUM: u8 = 3;
pub const TG_CLASS: u8 = 4;

// ---------------------------------------------------------------------------
// Identifier kinds (`Expr::ident_kind`)

pub const IK_NONE: u8 = 0;
/// A variable: located by `Request::Ident` at each evaluation.
pub const IK_VAR: u8 = 1;
/// A function: its address by `Request::Ident`.
pub const IK_FUNC: u8 = 2;

/// Reasons of `VarLoc::Unavailable` (shown in error messages).
pub const UA_OPTIMIZED_OUT: u8 = 0;
/// A register the unwinder did not recover in this frame.
pub const UA_REGISTER: u8 = 1;
/// Needs the value on entry to the function.
pub const UA_ENTRY_VALUE: u8 = 2;
/// Any other reason the caller could not locate the variable.
pub const UA_OTHER: u8 = 3;

// ---------------------------------------------------------------------------
// C++ standard-library operations (`Error::aux` of `Kind::CxxUnsupported`)

/// `x[i]`.
pub const CXOP_INDEX: u64 = 0;
/// `*x` or `x->m`.
pub const CXOP_DEREF: u64 = 1;
/// `x[i]@n` on a container whose elements are not contiguous.
pub const CXOP_AT: u64 = 2;
