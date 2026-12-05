//! x86-64 disassembler text: mnemonics and operands in Intel syntax, on
//! top of the `ldb-x86` length decoder.
//!
//! `ldb_x86::decode` finds the structure of an instruction (prefixes,
//! opcode map and byte, ModRM, SIB, displacement, immediate). This crate
//! names it: a table entry (`lookup`) gives the mnemonic and the operand
//! form, the operands are decoded into a structured view (`Operand`:
//! register class and number, memory base/index/scale/displacement and
//! size, immediate value, branch target), and `text` prints it the way
//! `objdump -d -M intel --no-show-raw-insn` does for a file without
//! symbols.
//!
//! # Usage
//!
//! ```
//! let code = [0x48, 0x8b, 0x45, 0xf8, 0xc3];
//! let mut buf = [0u8; ldb_disasm::MAX_TEXT];
//! let r = ldb_disasm::disasm(&code, 0, 0x401000, &mut buf);
//! assert_eq!(r.len, 4);
//! assert_eq!(&buf[..r.written], b"mov    rax,QWORD PTR [rbp-0x8]");
//! ```
//!
//! Wiring sketch for the shell (not done here):
//!
//! - `ldb disas`: for each address, `disasm(code, off, addr, &mut buf)`;
//!   print `buf[..r.written]` after the bytes column, advance by `r.len`.
//!   For a direct branch (`ldb_x86::flow`) or a RIP-relative operand the
//!   text ends with the target as `0x...` (operand, or `# 0x...`
//!   comment); the shell appends ` <sym+off>` from its symbol index, as
//!   objdump does.
//! - Viewer snapshot (`docs/viz-protocol.md`, code entries): `text` is
//!   the same string, `null` when `r.known` is false and the bytes did not
//!   decode (or keep `"(bad)"`).
//! - Crash report (fault operand): `decode(code, off, addr)` gives a
//!   `Decoded`; its memory operand (`Operand` with `kind == OK_MEM`) has
//!   the base and index registers (`regs::put_reg` names them), scale,
//!   displacement (EVEX compressed displacement already scaled), segment
//!   and size keyword; `put_operand_text` prints it alone (`QWORD PTR
//!   [rax+0x18]`), and the shell evaluates the address from frame 0's
//!   registers.
//!
//! # What is covered
//!
//! Hand-written tables (`gen/*.tab`, from the Intel SDM and AMD APM opcode
//! maps and instruction pages; `gen/gen.py` packs them into `tables.rs`):
//! the one-byte, `0F`, `0F 38` and `0F 3A` maps (integer, system, x87,
//! MMX, SSE to SSE4.2, AES, PCLMUL, SHA, GFNI, MPX, SSE4a, 3DNow!); VEX
//! (AVX, AVX2, FMA, F16C, BMI1/2, the AVX-512 opmask instructions, VAES,
//! VPCLMULQDQ, AVX-VNNI, AVX-IFMA, SHA512, SM3, SM4, AMD FMA4); EVEX
//! (AVX-512 F, CD, BW, DQ, VL, IFMA, VBMI, VBMI2, VNNI, BITALG, VPOPCNTDQ,
//! GFNI, VAES, VPCLMULQDQ, FP16) with masking, zeroing, broadcast,
//! rounding/SAE and compressed displacement; AMD XOP and TBM; REX2 (APX)
//! with r16-r31, `pushp`/`popp`, `jmpabs`.
//!
//! Not covered (prints `(bad)`): APX EVEX map 4 (the NDD/NF forms of the
//! integer instructions, `ccmp`, `push2`) and the APX EVEX forms of BMI,
//! AMX, AVX10.2, AVX-VNNI-INT8/16, AVX-NE-CONVERT, Key Locker, VIA
//! PadLock, Xeon Phi (AVX512ER/PF), USER_MSR, RAO-INT and other rare or
//! new extensions. An encoding without a table entry, or one the entry
//! forbids (a wrong W or vector length, vvvv not 1111 when unused, a
//! register form where only memory is allowed, a mask register number
//! above 7, masking rules), prints `(bad)` with `Disasm::known` false:
//! nothing is guessed. The length still comes from `ldb-x86`.
//!
//! # Deliberate differences from objdump
//!
//! - Branch targets and RIP-relative addresses are printed as `0x...`
//!   without a symbol (objdump prints `401020 <foo>` when the file has
//!   symbols and `0x401020` when it has none).
//! - `fwait` followed by an x87 instruction prints as two instructions
//!   (objdump folds them into `fstsw` and the like): the decoder decodes
//!   `9B` alone.
//! - A RIP-relative address with a `67` prefix is truncated to 32 bits,
//!   as the processor computes it (objdump prints 64 bits).
//! - A REX prefix followed by another prefix is ignored by the processor
//!   (`ldb-x86`) and printed as a prefix word of the same line (objdump
//!   prints it on a line of its own and may then decode the rest
//!   differently).
//! - With several segment prefixes, each is printed once and FS/GS apply
//!   to the memory operand (objdump marks the last one consumed and can
//!   print FS/GS twice).
//! - `66` on a rel8 branch: the target is cut to 16 bits and the prefix
//!   consumed, as `ldb-x86` computes it (AMD); objdump prints `data16`
//!   and the full target.
//! - Where objdump accepts what the processor rejects (EVEX.W ignored on
//!   some instructions, broadcast on byte/word instructions, the register
//!   form of `vmovss`/`vmovsd` printed with VEX.L), we print `(bad)` or
//!   the processor's reading.
//!
//! Measured (`tests/sweep.rs`, 106.7 million instructions of system
//! binaries and compiled vector code): identical to `objdump -d -M intel`
//! except two lines (a stray REX); identical to `llvm-objdump
//! --x86-asm-syntax=intel` after normalising its conventions for 99.72%,
//! the rest in named classes of LLVM conventions (`tests/sweep.rs`,
//! `llvm_explained`). Throughput about 8 million instructions/s
//! (`tests/throughput.rs`).
//!
//! # Core rules
//!
//! No allocation, no panics on any input: text goes into the caller's
//! buffer through `out::put_byte`, which never writes past its end
//! (`Disasm::truncated` reports a cut). Written for Aeneas (see
//! `docs/aeneas-notes.md`): plain loops, no iterators or closures, tables
//! as 256-entry literal arrays generated by `gen/gen.py` from the
//! hand-written `gen/*.tab` files.

// Clippy's suggestions here (`(a..=b).contains`, `checked_div`,
// `saturating_sub`, match guards) are constructs not tried with Aeneas.
#![allow(clippy::manual_range_contains)]
#![allow(clippy::collapsible_match)]
#![allow(clippy::manual_checked_ops)]
#![allow(clippy::implicit_saturating_sub)]

pub mod analyze;
pub mod lookup;
pub mod operand;
pub mod out;
pub mod prefix;
pub mod regs;
pub mod tables;
pub mod text;

pub use analyze::{analyze, Decoded};
pub use operand::Operand;

/// Longest text one instruction needs (prefix words, a 20-character
/// mnemonic, four operands with decorations, the RIP comment), with room
/// to spare. A buffer of this size never truncates.
pub const MAX_TEXT: usize = 192;

/// The result of `disasm`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disasm {
    /// Bytes the instruction occupies; 1 when the bytes do not decode
    /// (the text is then `(bad)`).
    pub len: usize,
    /// Bytes of text written to the output buffer.
    pub written: usize,
    /// The text did not fit and was cut after `written` bytes.
    pub truncated: bool,
    /// The bytes decoded and a table entry names the instruction.
    pub known: bool,
}

/// Decodes the instruction at `bytes[offset..]`, located at address
/// `addr`, into its structured view.
pub fn decode(bytes: &[u8], offset: usize, addr: u64) -> Result<Decoded, ldb_x86::Error> {
    let x = ldb_x86::decode(bytes, offset)?;
    let code = &bytes[offset..];
    Ok(analyze(code, x, addr))
}

/// Writes the Intel-syntax text of `d` into `out`. Returns the bytes
/// written and whether the text was cut.
pub fn write_text(d: Decoded, out: &mut [u8]) -> (usize, bool) {
    let end = text::put_insn(out, 0, d);
    if end > out.len() {
        (out.len(), true)
    } else {
        (end, false)
    }
}

/// Writes one operand of `d` alone (`QWORD PTR [rax+0x18]`, `rcx`,
/// `0x10`), without decorations. Returns the bytes written and whether
/// the text was cut.
pub fn put_operand_text(o: Operand, out: &mut [u8]) -> (usize, bool) {
    let end = text::put_operand(out, 0, o);
    if end > out.len() {
        (out.len(), true)
    } else {
        (end, false)
    }
}

fn bad_text(out: &mut [u8]) -> Disasm {
    let end = out::put(out, 0, b"(bad)");
    Disasm {
        len: 1,
        written: if end > out.len() { out.len() } else { end },
        truncated: end > out.len(),
        known: false,
    }
}

/// Disassembles the instruction at `bytes[offset..]`, located at address
/// `addr`, into `out` (Intel syntax, objdump style). Never writes past the
/// end of `out`; `MAX_TEXT` bytes are always enough.
pub fn disasm(bytes: &[u8], offset: usize, addr: u64, out: &mut [u8]) -> Disasm {
    match decode(bytes, offset, addr) {
        Ok(d) => {
            let (written, truncated) = write_text(d, out);
            Disasm {
                len: d.insn.len,
                written,
                truncated,
                known: d.known,
            }
        }
        Err(_) => bad_text(out),
    }
}
