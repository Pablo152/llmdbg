//! The call-frame instruction interpreter (DWARF 5 section 6.4.2).
//!
//! The state lives in an `UnwindContext` of fixed size: the current rule set
//! (CFA rule and one rule per register), the rule set after the CIE's initial
//! instructions (for `DW_CFA_restore`), and a stack of remembered rule sets.
//! `Program::step` decodes one instruction and applies it to the context;
//! instructions that move the location are reported as `Step::Advance` and
//! left to the caller, who decides whether the target PC was passed.
//! `FrameSection::unwind_row` does the whole job for one PC.
//!
//! Bounds, both fixed so the state is a plain value with no allocation:
//!
//! - `MAX_REGS = 128` register columns. x86-64 uses 0 to 16 for CFI in
//!   practice, and its numbering runs to 125 (`k7`); AArch64 needs 0 to 34
//!   and 64 to 95 (vector registers); RISC-V 0 to 63, its vector registers
//!   96 to 127; i386, ARM and s390x fit as well. A rule for a register of
//!   128 or more is `Error::RegisterOutOfRange`. The registers a rule names
//!   as a source (`DW_CFA_register`, the CFA register) are not bounded:
//!   they are only reported.
//! - `MAX_STACK = 8` remembered states. Compilers emit `remember_state` /
//!   `restore_state` in pairs around each epilogue, not nested (glibc,
//!   GCC- and clang-built code reach a depth of 1); 8 leaves room for hand
//!   written assembly. Overflow is `Error::StackOverflow`, popping an empty
//!   stack `Error::StackUnderflow`.
//!
//! Arithmetic: register and CFA offsets are computed modulo 2^64
//! (`wrapping_mul` of the operand and the data alignment factor, read as
//! two's complement); they are offsets to be added to target addresses,
//! which wrap too, so this never changes a well-formed result and never
//! fails on a malformed one. Code locations are checked: an advance that
//! overflows 64 bits is `Error::AddressOverflow`, since a wrapped location
//! would break the ordering of rows. An alignment factor of 0 is accepted
//! (every advance or offset is then 0).

use crate::consts::*;
use crate::pointer::{read_encoded_value, PointerContext};
use crate::{add, sleb, to_usize, uleb, Cie, Error, Fde, FrameSection};
use ldb_bytes::read;

/// Number of register columns of a rule set.
pub const MAX_REGS: usize = 128;
/// Depth of the `DW_CFA_remember_state` stack.
pub const MAX_STACK: usize = 8;

/// How to recover a register of the caller (DWARF 5 section 6.4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegRule {
    /// Neither the CIE nor the FDE gave a rule: the ABI's default applies.
    Unspecified,
    /// The register has no recoverable value in the caller.
    Undefined,
    /// The register has the same value as in the callee.
    SameValue,
    /// Saved at address CFA + N.
    Offset(i64),
    /// The value is CFA + N.
    ValOffset(i64),
    /// Saved in another register (its DWARF number).
    Register(u64),
    /// Saved at the address computed by the DWARF expression at (section
    /// offset, length); the CFA is pushed on the stack first.
    Expression(usize, usize),
    /// The value is the result of that expression.
    ValExpression(usize, usize),
    /// Defined outside DWARF by the augmenter. No instruction produces it.
    Architectural,
}

/// How to compute the CFA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfaRule {
    /// No `DW_CFA_def_cfa*` yet.
    Unspecified,
    /// Register (DWARF number) plus offset.
    RegisterOffset(u64, i64),
    /// The DWARF expression at (section offset, length).
    Expression(usize, usize),
}

/// One row's rules.
#[derive(Debug, Clone, Copy)]
pub struct RuleSet {
    pub cfa: CfaRule,
    pub regs: [RegRule; MAX_REGS],
}

/// The rule set where nothing is specified.
pub const EMPTY_RULES: RuleSet = RuleSet {
    cfa: CfaRule::Unspecified,
    regs: [RegRule::Unspecified; MAX_REGS],
};

/// The interpreter state. About 28 KB; allocate it once and reuse it.
/// Not `Clone`: a derived `Clone` that is not `Copy` would call
/// `Clone` for arrays, which Aeneas may not model.
#[derive(Debug)]
pub struct UnwindContext {
    location: u64,
    end: u64,
    current: RuleSet,
    initial: RuleSet,
    stack: [RuleSet; MAX_STACK],
    depth: usize,
    args_size: u64,
}

impl Default for UnwindContext {
    fn default() -> UnwindContext {
        UnwindContext::new()
    }
}

impl UnwindContext {
    pub fn new() -> UnwindContext {
        UnwindContext {
            location: 0,
            end: 0,
            current: EMPTY_RULES,
            initial: EMPTY_RULES,
            stack: [EMPTY_RULES; MAX_STACK],
            depth: 0,
            args_size: 0,
        }
    }

    /// Clears everything.
    pub fn reset(&mut self) {
        self.location = 0;
        self.end = 0;
        self.current = EMPTY_RULES;
        self.initial = EMPTY_RULES;
        self.depth = 0;
        self.args_size = 0;
    }

    /// The first address the current row covers.
    pub fn location(&self) -> u64 {
        self.location
    }

    /// One past the last address the current row covers, once
    /// `FrameSection::unwind_row` has run.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// Moves the location, for callers that drive `Program::step` and accept
    /// a `Step::Advance`.
    pub fn set_location(&mut self, loc: u64) {
        self.location = loc;
    }

    pub fn cfa(&self) -> CfaRule {
        self.current.cfa
    }

    /// The rule for register `reg`; `Unspecified` for registers past
    /// `MAX_REGS`, which no instruction can have set.
    pub fn rule(&self, reg: u64) -> RegRule {
        if reg < MAX_REGS as u64 {
            self.current.regs[reg as usize]
        } else {
            RegRule::Unspecified
        }
    }

    /// The rule for `reg` after the CIE's initial instructions.
    pub fn initial_rule(&self, reg: u64) -> RegRule {
        if reg < MAX_REGS as u64 {
            self.initial.regs[reg as usize]
        } else {
            RegRule::Unspecified
        }
    }

    /// The whole current rule set.
    pub fn rules(&self) -> RuleSet {
        self.current
    }

    /// The last `DW_CFA_GNU_args_size` operand (0 if none).
    pub fn args_size(&self) -> u64 {
        self.args_size
    }

    /// The number of remembered states.
    pub fn stack_depth(&self) -> usize {
        self.depth
    }
}

/// What one instruction did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A rule change (or a no-op), applied; the offset of the next
    /// instruction.
    Next(usize),
    /// A location change, not applied: the offset of the next instruction
    /// and the new location. The current row ends where the new one starts.
    Advance(usize, u64),
}

/// A CIE's initial instructions or an FDE's instructions, with what is
/// needed to decode them.
#[derive(Debug, Clone, Copy)]
pub struct Program<'a> {
    /// The section, cut at the end of the entry.
    data: &'a [u8],
    start: usize,
    code_alignment: u64,
    data_alignment: i64,
    /// Encoding of `DW_CFA_set_loc` operands.
    encoding: u8,
    ptr: PointerContext,
    in_cie: bool,
}

/// `reg` as an index into a rule set.
fn reg_index(reg: u64) -> Result<usize, Error> {
    if reg < MAX_REGS as u64 {
        Ok(reg as usize)
    } else {
        Err(Error::RegisterOutOfRange)
    }
}

fn set_rule(ctx: &mut UnwindContext, reg: u64, rule: RegRule) -> Result<(), Error> {
    let i = reg_index(reg)?;
    ctx.current.regs[i] = rule;
    Ok(())
}

/// An unsigned operand times the data alignment factor, modulo 2^64.
fn factor_u(v: u64, daf: i64) -> i64 {
    v.wrapping_mul(daf as u64) as i64
}

/// A signed operand times the data alignment factor, modulo 2^64.
fn factor_s(v: i64, daf: i64) -> i64 {
    (v as u64).wrapping_mul(daf as u64) as i64
}

/// `DW_CFA_remember_state`: pushes the current rules.
fn remember(ctx: &mut UnwindContext) -> Result<(), Error> {
    if ctx.depth >= MAX_STACK {
        return Err(Error::StackOverflow);
    }
    ctx.stack[ctx.depth] = ctx.current;
    ctx.depth += 1;
    Ok(())
}

/// `DW_CFA_restore_state`: pops the rules, the CFA rule included, as the GNU
/// and LLVM unwinders do; compilers rely on it around epilogues.
fn restore_state(ctx: &mut UnwindContext) -> Result<(), Error> {
    // `depth > MAX_STACK` cannot happen (`depth` is private and only
    // `remember` raises it, up to `MAX_STACK`); checked so that this function
    // does not rely on that invariant for its totality.
    if ctx.depth == 0 || ctx.depth > MAX_STACK {
        return Err(Error::StackUnderflow);
    }
    ctx.depth -= 1;
    ctx.current = ctx.stack[ctx.depth];
    Ok(())
}

/// `DW_CFA_def_cfa_register`: keeps the offset of a register+offset rule;
/// from any other rule the offset is 0, as the GNU and LLVM unwinders do.
fn def_cfa_register(ctx: &mut UnwindContext, reg: u64) {
    let o = match ctx.current.cfa {
        CfaRule::RegisterOffset(_, o) => o,
        _ => 0,
    };
    ctx.current.cfa = CfaRule::RegisterOffset(reg, o);
}

/// `DW_CFA_def_cfa_offset*`: only for a register+offset rule.
fn def_cfa_offset(ctx: &mut UnwindContext, offset: i64) -> Result<(), Error> {
    match ctx.current.cfa {
        CfaRule::RegisterOffset(r, _) => {
            ctx.current.cfa = CfaRule::RegisterOffset(r, offset);
            Ok(())
        }
        _ => Err(Error::BadCfaRule),
    }
}

impl<'a> Program<'a> {
    /// Offset of the first instruction.
    pub fn start(self) -> usize {
        self.start
    }

    /// Offset just past the last instruction.
    pub fn end(self) -> usize {
        self.data.len()
    }

    /// A location advance of `delta` code alignment units.
    fn advance(self, ctx: &UnwindContext, next: usize, delta: u64) -> Result<Step, Error> {
        if self.in_cie {
            return Err(Error::InstructionInCie);
        }
        let adv = match delta.checked_mul(self.code_alignment) {
            Some(a) => a,
            None => return Err(Error::AddressOverflow),
        };
        match ctx.location.checked_add(adv) {
            Some(l) => Ok(Step::Advance(next, l)),
            None => Err(Error::AddressOverflow),
        }
    }

    /// `DW_CFA_set_loc`, operand at `p`, encoded as the FDE's addresses.
    fn set_loc(self, ctx: &UnwindContext, p: usize) -> Result<Step, Error> {
        if self.in_cie {
            return Err(Error::InstructionInCie);
        }
        let (loc, q) = read_encoded_value(self.data, p, self.encoding, self.ptr)?;
        if loc < ctx.location {
            return Err(Error::BadSetLoc);
        }
        Ok(Step::Advance(q, loc))
    }

    /// `DW_CFA_restore`: the rule the CIE gave.
    fn restore(self, ctx: &mut UnwindContext, reg: u64) -> Result<(), Error> {
        if self.in_cie {
            return Err(Error::InstructionInCie);
        }
        let i = reg_index(reg)?;
        ctx.current.regs[i] = ctx.initial.regs[i];
        Ok(())
    }

    /// A ULEB128 length and that many bytes at `p`: (offset, length, end).
    fn block(self, p: usize) -> Result<(usize, usize, usize), Error> {
        let (len, q) = uleb(self.data, p)?;
        let len = to_usize(len)?;
        let e = read::range_end(self.data, q, len)?;
        Ok((q, len, e))
    }

    /// Decodes the instruction at `off` and applies it to `ctx`, except a
    /// location change, which is returned. On success the next offset is
    /// always greater than `off`.
    pub fn step(self, ctx: &mut UnwindContext, off: usize) -> Result<Step, Error> {
        let d = self.data;
        let op = read::u8_at(d, off)?;
        let p = add(off, 1)?;
        let high = op & DW_CFA_HIGH_MASK;
        let low = (op & DW_CFA_LOW_MASK) as u64;
        let daf = self.data_alignment;
        if high == DW_CFA_ADVANCE_LOC {
            return self.advance(ctx, p, low);
        }
        if high == DW_CFA_OFFSET {
            let (v, q) = uleb(d, p)?;
            set_rule(ctx, low, RegRule::Offset(factor_u(v, daf)))?;
            return Ok(Step::Next(q));
        }
        if high == DW_CFA_RESTORE {
            self.restore(ctx, low)?;
            return Ok(Step::Next(p));
        }
        // A flat `match` on constants: an `else if` chain this long nests so
        // deep in the generated Lean that it no longer parses.
        match op {
            DW_CFA_NOP => Ok(Step::Next(p)),
            DW_CFA_SET_LOC => self.set_loc(ctx, p),
            DW_CFA_ADVANCE_LOC1 => {
                let v = read::u8_at(d, p)?;
                self.advance(ctx, add(p, 1)?, v as u64)
            }
            DW_CFA_ADVANCE_LOC2 => {
                let v = read::u16_le(d, p)?;
                self.advance(ctx, add(p, 2)?, v as u64)
            }
            DW_CFA_ADVANCE_LOC4 => {
                let v = read::u32_le(d, p)?;
                self.advance(ctx, add(p, 4)?, v as u64)
            }
            DW_CFA_OFFSET_EXTENDED => {
                let (r, q) = uleb(d, p)?;
                let (v, q) = uleb(d, q)?;
                set_rule(ctx, r, RegRule::Offset(factor_u(v, daf)))?;
                Ok(Step::Next(q))
            }
            DW_CFA_RESTORE_EXTENDED => {
                let (r, q) = uleb(d, p)?;
                self.restore(ctx, r)?;
                Ok(Step::Next(q))
            }
            DW_CFA_UNDEFINED => {
                let (r, q) = uleb(d, p)?;
                set_rule(ctx, r, RegRule::Undefined)?;
                Ok(Step::Next(q))
            }
            DW_CFA_SAME_VALUE => {
                let (r, q) = uleb(d, p)?;
                set_rule(ctx, r, RegRule::SameValue)?;
                Ok(Step::Next(q))
            }
            DW_CFA_REGISTER => {
                let (r, q) = uleb(d, p)?;
                let (r2, q) = uleb(d, q)?;
                set_rule(ctx, r, RegRule::Register(r2))?;
                Ok(Step::Next(q))
            }
            DW_CFA_REMEMBER_STATE => {
                remember(ctx)?;
                Ok(Step::Next(p))
            }
            DW_CFA_RESTORE_STATE => {
                restore_state(ctx)?;
                Ok(Step::Next(p))
            }
            DW_CFA_DEF_CFA => {
                let (r, q) = uleb(d, p)?;
                let (v, q) = uleb(d, q)?;
                ctx.current.cfa = CfaRule::RegisterOffset(r, v as i64);
                Ok(Step::Next(q))
            }
            DW_CFA_DEF_CFA_SF => {
                let (r, q) = uleb(d, p)?;
                let (v, q) = sleb(d, q)?;
                ctx.current.cfa = CfaRule::RegisterOffset(r, factor_s(v, daf));
                Ok(Step::Next(q))
            }
            DW_CFA_DEF_CFA_REGISTER => {
                let (r, q) = uleb(d, p)?;
                def_cfa_register(ctx, r);
                Ok(Step::Next(q))
            }
            DW_CFA_DEF_CFA_OFFSET => {
                let (v, q) = uleb(d, p)?;
                def_cfa_offset(ctx, v as i64)?;
                Ok(Step::Next(q))
            }
            DW_CFA_DEF_CFA_OFFSET_SF => {
                let (v, q) = sleb(d, p)?;
                def_cfa_offset(ctx, factor_s(v, daf))?;
                Ok(Step::Next(q))
            }
            DW_CFA_DEF_CFA_EXPRESSION => {
                let (o, len, e) = self.block(p)?;
                ctx.current.cfa = CfaRule::Expression(o, len);
                Ok(Step::Next(e))
            }
            DW_CFA_EXPRESSION => {
                let (r, q) = uleb(d, p)?;
                let (o, len, e) = self.block(q)?;
                set_rule(ctx, r, RegRule::Expression(o, len))?;
                Ok(Step::Next(e))
            }
            DW_CFA_VAL_EXPRESSION => {
                let (r, q) = uleb(d, p)?;
                let (o, len, e) = self.block(q)?;
                set_rule(ctx, r, RegRule::ValExpression(o, len))?;
                Ok(Step::Next(e))
            }
            DW_CFA_OFFSET_EXTENDED_SF => {
                let (r, q) = uleb(d, p)?;
                let (v, q) = sleb(d, q)?;
                set_rule(ctx, r, RegRule::Offset(factor_s(v, daf)))?;
                Ok(Step::Next(q))
            }
            DW_CFA_VAL_OFFSET => {
                let (r, q) = uleb(d, p)?;
                let (v, q) = uleb(d, q)?;
                set_rule(ctx, r, RegRule::ValOffset(factor_u(v, daf)))?;
                Ok(Step::Next(q))
            }
            DW_CFA_VAL_OFFSET_SF => {
                let (r, q) = uleb(d, p)?;
                let (v, q) = sleb(d, q)?;
                set_rule(ctx, r, RegRule::ValOffset(factor_s(v, daf)))?;
                Ok(Step::Next(q))
            }
            DW_CFA_GNU_ARGS_SIZE => {
                let (v, q) = uleb(d, p)?;
                ctx.args_size = v;
                Ok(Step::Next(q))
            }
            DW_CFA_GNU_NEGATIVE_OFFSET_EXTENDED => {
                let (r, q) = uleb(d, p)?;
                let (v, q) = uleb(d, q)?;
                let neg = 0u64.wrapping_sub(factor_u(v, daf) as u64) as i64;
                set_rule(ctx, r, RegRule::Offset(neg))?;
                Ok(Step::Next(q))
            }
            DW_CFA_GNU_WINDOW_SAVE
            | DW_CFA_AARCH64_NEGATE_RA_STATE_WITH_PC
            | DW_CFA_MIPS_ADVANCE_LOC8 => Err(Error::Unsupported),
            _ => Err(Error::UnknownInstruction),
        }
    }

    /// Runs the instructions from the start. Stops before the first location
    /// change past `pc` and records its target as the row's end (if lower
    /// than the end already in `ctx`). In a CIE, location changes are errors.
    pub fn run(self, ctx: &mut UnwindContext, pc: u64) -> Result<(), Error> {
        let mut off = self.start;
        while off < self.data.len() {
            let s = self.step(ctx, off)?;
            match s {
                Step::Next(n) => {
                    if n <= off {
                        return Err(Error::NoProgress);
                    }
                    off = n;
                }
                Step::Advance(n, loc) => {
                    if n <= off {
                        return Err(Error::NoProgress);
                    }
                    if loc > pc {
                        if loc < ctx.end {
                            ctx.end = loc;
                        }
                        return Ok(());
                    }
                    ctx.location = loc;
                    off = n;
                }
            }
        }
        Ok(())
    }
}

impl<'a> FrameSection<'a> {
    /// The initial instructions of `cie`.
    pub fn cie_program(self, cie: Cie) -> Program<'a> {
        let end = if cie.end <= self.data.len() {
            cie.end
        } else {
            self.data.len()
        };
        Program {
            data: &self.data[..end],
            start: cie.instructions,
            code_alignment: cie.code_alignment_factor,
            data_alignment: cie.data_alignment_factor,
            encoding: cie.fde_encoding,
            ptr: self.pointer_context(cie.address_size, None),
            in_cie: true,
        }
    }

    /// The instructions of `fde`, whose CIE is `cie`.
    pub fn fde_program(self, cie: Cie, fde: Fde) -> Program<'a> {
        let end = if fde.end <= self.data.len() {
            fde.end
        } else {
            self.data.len()
        };
        Program {
            data: &self.data[..end],
            start: fde.instructions,
            code_alignment: cie.code_alignment_factor,
            data_alignment: cie.data_alignment_factor,
            encoding: cie.fde_encoding,
            ptr: self.pointer_context(cie.address_size, Some(fde.initial_location)),
            in_cie: false,
        }
    }

    /// Resets `ctx` and runs the initial instructions of `cie`; they become
    /// the rules `DW_CFA_restore` returns to.
    pub fn run_cie(self, cie: Cie, ctx: &mut UnwindContext) -> Result<(), Error> {
        ctx.reset();
        ctx.end = u64::MAX;
        self.cie_program(cie).run(ctx, u64::MAX)?;
        ctx.initial = ctx.current;
        Ok(())
    }

    /// Prepares `ctx` for `fde`: runs the CIE's instructions and sets the
    /// location to the FDE's start and the end to the FDE's end. A caller
    /// can then drive `fde_program(..).step` to see every row.
    pub fn start_fde(self, cie: Cie, fde: Fde, ctx: &mut UnwindContext) -> Result<(), Error> {
        self.run_cie(cie, ctx)?;
        ctx.location = fde.initial_location;
        ctx.end = fde.end_address();
        Ok(())
    }

    /// Computes the row of `fde` that covers `pc` into `ctx`: afterwards
    /// `ctx.location()..ctx.end()` is the row's address range, `ctx.cfa()`
    /// and `ctx.rule(r)` its rules.
    pub fn unwind_row(
        self,
        cie: Cie,
        fde: Fde,
        pc: u64,
        ctx: &mut UnwindContext,
    ) -> Result<(), Error> {
        if !fde.contains(pc) {
            return Err(Error::PcOutOfRange);
        }
        self.start_fde(cie, fde, ctx)?;
        self.fde_program(cie, fde).run(ctx, pc)
    }
}
