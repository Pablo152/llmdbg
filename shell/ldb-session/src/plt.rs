//! Names of PLT entries and GOT slots: `call 0x401050` is a call of `printf@plt`, and
//! `call QWORD PTR [rip+0x2fd2]` (`-fno-plt`) a call through the GOT slot `malloc@got`.
//!
//! A PLT entry is a stub that jumps through a GOT slot (`jmp QWORD PTR [rip+disp]`, with
//! `endbr64` before it and `bnd` on it in IBT layouts), and the dynamic relocation of
//! that slot names the function: `R_X86_64_JUMP_SLOT` (`.rela.plt`) or
//! `R_X86_64_GLOB_DAT` (`.rela.dyn`, for `.plt.got`), with a `.dynsym` symbol, or
//! `R_X86_64_IRELATIVE` without one (`*ABS*+0x4011b0@plt`, an IFUNC of a static binary).
//! The stubs are found by decoding the PLT sections rather than from a fixed layout, so
//! the lazy `.plt` (16-byte entries after a 16-byte header), the `-z now` and IBT layouts
//! (`.plt.sec`, whose entries are the call targets), `.plt.got`, and lld's variants are
//! all read the same way. Each entry is named `<symbol>@plt`, as objdump names them, and
//! spans from its first instruction (the `endbr64` before the jump, else the jump) to the
//! next entry or the section's end.
//!
//! A GOT slot (8 bytes) is named after the address its relocation stores there
//! (`GotSlot::held`): the symbol of an `R_X86_64_GLOB_DAT` or `R_X86_64_JUMP_SLOT`
//! relocation, and in a `.got` section also of an `R_X86_64_64`, the IFUNC resolver of an
//! `R_X86_64_IRELATIVE` and the address of an `R_X86_64_RELATIVE` (the index turns those
//! two into symbol names, `Index::function_at`). Code compiled with `-fno-plt` or
//! `__attribute__((noplt))` calls through these slots without a stub
//! (`call QWORD PTR [rip+0x2fd2]`), PIC code loads data addresses from them, and the PLT
//! stubs jump through them; objdump names such a slot `malloc@GLIBC_2.2.5`, ldb
//! `malloc@got`, so that the slot is not mistaken for the function. A slot of an
//! `R_X86_64_TPOFF64` relocation holds a TLS variable's offset from the thread pointer
//! (initial-exec TLS: `mov rax,QWORD PTR [rip+...]`, then `fs:[rax]`); ldb names it
//! `errno@gottpoff`, as the assembler spells that slot.

use crate::elffile::ElfFile;

const SHT_RELA: u32 = 4;
const SHF_ALLOC: u64 = 2;
const SHF_EXECINSTR: u64 = 4;
const R_X86_64_64: u32 = 1;
const R_X86_64_GLOB_DAT: u32 = 6;
const R_X86_64_JUMP_SLOT: u32 = 7;
const R_X86_64_RELATIVE: u32 = 8;
const R_X86_64_TPOFF64: u32 = 18;
const R_X86_64_IRELATIVE: u32 = 37;
const ENDBR64: [u8; 4] = [0xf3, 0x0f, 0x1e, 0xfa];
/// Sections larger than this are not decoded (corrupt headers).
const MAX_SECTION: u64 = 1 << 24;

/// One PLT entry (link-time addresses).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PltEntry {
    pub start: u64,
    pub end: u64,
    /// `printf@plt`.
    pub name: String,
}

/// What a GOT slot holds once the dynamic linker has filled it in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// The address of a symbol (`malloc`, `stdout`), plus an addend (`R_X86_64_64`; 0
    /// for the others).
    Symbol(String, i64),
    /// What the IFUNC resolver at this link-time address returns (`R_X86_64_IRELATIVE`).
    Ifunc(u64),
    /// This link-time address of the file, relocated (`R_X86_64_RELATIVE`).
    Addr(u64),
    /// The offset of a TLS symbol (plus an addend) from the thread pointer
    /// (`R_X86_64_TPOFF64`), not an address.
    TpOff(String, i64),
}

/// A GOT slot with a relocation (link-time address).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GotSlot {
    pub addr: u64,
    pub held: Held,
}

/// The PLT entries of a file, sorted by address, and its GOT slots.
#[derive(Clone, Debug, Default)]
pub struct Plt {
    /// `[start, end)` of each PLT section.
    sections: Vec<(u64, u64)>,
    pub entries: Vec<PltEntry>,
    /// Sorted by address, one per slot.
    pub got: Vec<GotSlot>,
}

impl Plt {
    /// Reads the PLT sections and the GOT relocations of `elf`.
    pub fn of(elf: &ElfFile) -> Plt {
        let relocs = relocations(elf);
        let mut plt = Plt { got: got_slots(elf, &relocs), ..Default::default() };
        // The name of each slot a PLT stub may jump through.
        let names: Vec<(u64, String)> = relocs
            .iter()
            .filter_map(|r| match (r.kind, &r.sym) {
                (R_X86_64_JUMP_SLOT | R_X86_64_GLOB_DAT, Some(n)) => Some((r.offset, n.clone())),
                (R_X86_64_IRELATIVE, _) => Some((r.offset, format!("*ABS*+{:#x}", r.addend))),
                _ => None,
            })
            .collect();
        if names.is_empty() {
            return plt;
        }
        for sec in &elf.sections {
            let plt_like = sec.name == ".plt" || sec.name.starts_with(".plt.") || sec.name == ".iplt";
            if !plt_like || sec.flags & SHF_EXECINSTR == 0 || sec.size == 0 || sec.size > MAX_SECTION {
                continue;
            }
            let code = elf.sec_bytes(sec);
            if code.len() as u64 != sec.size {
                continue;
            }
            let end = sec.addr + sec.size;
            plt.sections.push((sec.addr, end));
            let mut found: Vec<(u64, String)> = Vec::new();
            for (start, slot) in stubs(code, sec.addr) {
                if let Some(n) = names.iter().find(|(s, _)| *s == slot).map(|(_, n)| n) {
                    found.push((start, format!("{n}@plt")));
                }
            }
            for (i, (start, name)) in found.iter().enumerate() {
                let next = found.get(i + 1).map_or(end, |x| x.0);
                plt.entries.push(PltEntry { start: *start, end: next, name: name.clone() });
            }
        }
        plt.entries.sort_by_key(|e| e.start);
        plt
    }

    /// The entry containing the link-time address `addr`.
    pub fn lookup(&self, addr: u64) -> Option<&PltEntry> {
        if !self.sections.iter().any(|&(lo, hi)| addr >= lo && addr < hi) {
            return None;
        }
        let i = self.entries.partition_point(|e| e.start <= addr);
        let e = self.entries.get(i.checked_sub(1)?)?;
        (addr < e.end).then_some(e)
    }

    /// The GOT slot holding the link-time address `addr`.
    pub fn got_slot(&self, addr: u64) -> Option<&GotSlot> {
        let i = self.got.partition_point(|g| g.addr <= addr);
        let g = self.got.get(i.checked_sub(1)?)?;
        (addr - g.addr < 8).then_some(g)
    }
}

/// One dynamic relocation of the kinds named here.
struct Reloc {
    offset: u64,
    kind: u32,
    /// Its `.dynsym` symbol's name, when it has one.
    sym: Option<String>,
    addend: i64,
}

/// The relocations of the allocated RELA sections (`.rela.dyn`, `.rela.plt`) of the kinds
/// that fill code pointers or GOT slots.
fn relocations(elf: &ElfFile) -> Vec<Reloc> {
    let Ok(parsed) = ldb_elf::Elf::parse(elf.data()) else { return Vec::new() };
    let dynsym = parsed.dynsym().ok().flatten();
    let mut out = Vec::new();
    for sec in &elf.sections {
        if sec.sh_type != SHT_RELA || sec.flags & SHF_ALLOC == 0 {
            continue;
        }
        for r in elf.sec_bytes(sec).chunks_exact(24) {
            let offset = u64::from_le_bytes(r[0..8].try_into().unwrap());
            let info = u64::from_le_bytes(r[8..16].try_into().unwrap());
            let addend = i64::from_le_bytes(r[16..24].try_into().unwrap());
            let (sym, kind) = ((info >> 32) as usize, info as u32);
            if !matches!(kind, R_X86_64_64 | R_X86_64_GLOB_DAT | R_X86_64_JUMP_SLOT | R_X86_64_RELATIVE | R_X86_64_TPOFF64 | R_X86_64_IRELATIVE) {
                continue;
            }
            let sym = (sym != 0)
                .then_some(dynsym)
                .flatten()
                .and_then(|t| t.symbol(sym).ok().and_then(|s| t.symbol_name(&s).ok()))
                .filter(|n| !n.is_empty())
                .map(|n| String::from_utf8_lossy(n).into_owned());
            out.push(Reloc { offset, kind, sym, addend });
        }
    }
    out
}

/// The GOT slots `relocs` fill, sorted by address (the first relocation of a slot).
fn got_slots(elf: &ElfFile, relocs: &[Reloc]) -> Vec<GotSlot> {
    let got: Vec<(u64, u64)> = elf
        .sections
        .iter()
        .filter(|s| (s.name == ".got" || s.name.starts_with(".got.")) && s.flags & SHF_ALLOC != 0)
        .map(|s| (s.addr, s.addr.saturating_add(s.size)))
        .collect();
    let in_got = |a: u64| got.iter().any(|&(lo, hi)| a >= lo && a < hi);
    let mut out: Vec<GotSlot> = relocs
        .iter()
        .filter_map(|r| {
            let held = match (r.kind, &r.sym) {
                // The addend of these does not change what the slot holds (glibc's own
                // JUMP_SLOTs carry their PLT entry's address there; objdump ignores it).
                (R_X86_64_GLOB_DAT | R_X86_64_JUMP_SLOT, Some(n)) => Held::Symbol(n.clone(), 0),
                (R_X86_64_64, Some(n)) if in_got(r.offset) => Held::Symbol(n.clone(), r.addend),
                (R_X86_64_IRELATIVE, _) if in_got(r.offset) => Held::Ifunc(r.addend as u64),
                (R_X86_64_RELATIVE, _) if in_got(r.offset) => Held::Addr(r.addend as u64),
                (R_X86_64_TPOFF64, Some(n)) => Held::TpOff(n.clone(), r.addend),
                _ => return None,
            };
            Some(GotSlot { addr: r.offset, held })
        })
        .collect();
    out.sort_by_key(|g| g.addr);
    out.dedup_by_key(|g| g.addr);
    out
}

/// The stubs of a PLT section's `code` (at `addr`): (first instruction, GOT slot) of each
/// indirect jump through a RIP-relative memory operand.
pub fn stubs(code: &[u8], addr: u64) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let mut off = 0usize;
    let mut prev_endbr: Option<usize> = None;
    while off < code.len() {
        let at = addr + off as u64;
        let Ok(d) = ldb_disasm::decode(code, off, at) else {
            off += 1;
            prev_endbr = None;
            continue;
        };
        let len = d.insn.len.max(1);
        if let ldb_x86::Flow::JumpIndirect(_) = ldb_x86::flow(d.insn, at) {
            let slot = d.ops[..(d.nops as usize).min(4)]
                .iter()
                .find(|o| o.kind == ldb_disasm::operand::OK_MEM && o.base_cls == ldb_disasm::regs::RC_RIP)
                .map(|o| o.value);
            if let Some(slot) = slot {
                let start = prev_endbr.unwrap_or(off);
                out.push((addr + start as u64, slot));
            }
        }
        prev_endbr = (code.get(off..off + 4) == Some(&ENDBR64[..]) && len == 4).then_some(off);
        off += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stubs_of_the_lazy_and_ibt_layouts() {
        // Lazy .plt at 0x401020: PLT0 (push [rip+0x2fe2]; jmp [rip+0x2fe4]; nop), then
        // entries jmp [rip+X]; push N; jmp PLT0.
        let mut lazy = vec![0xff, 0x35, 0xe2, 0x2f, 0x00, 0x00, 0xff, 0x25, 0xe4, 0x2f, 0x00, 0x00, 0x0f, 0x1f, 0x40, 0x00];
        lazy.extend_from_slice(&[0xff, 0x25, 0xe2, 0x2f, 0x00, 0x00, 0x68, 0x00, 0x00, 0x00, 0x00, 0xe9, 0xe0, 0xff, 0xff, 0xff]);
        lazy.extend_from_slice(&[0xff, 0x25, 0xda, 0x2f, 0x00, 0x00, 0x68, 0x01, 0x00, 0x00, 0x00, 0xe9, 0xd0, 0xff, 0xff, 0xff]);
        let s = stubs(&lazy, 0x401020);
        // PLT0's jump through GOT+16, then one per entry: the slot is the next
        // instruction's address plus the displacement.
        assert_eq!(s, vec![(0x401026, 0x401026 + 6 + 0x2fe4), (0x401030, 0x401036 + 0x2fe2), (0x401040, 0x401046 + 0x2fda)]);
        // IBT .plt.sec at 0x401060: endbr64; bnd jmp [rip+X]; nop DWORD PTR [rax+rax*1+0x0].
        let mut sec = Vec::new();
        for disp in [0x2fb2u32, 0x2faa] {
            sec.extend_from_slice(&ENDBR64);
            sec.extend_from_slice(&[0xf2, 0xff, 0x25]);
            sec.extend_from_slice(&disp.to_le_bytes());
            sec.extend_from_slice(&[0x0f, 0x1f, 0x44, 0x00, 0x00]);
        }
        let s = stubs(&sec, 0x401060);
        assert_eq!(s, vec![(0x401060, 0x40106b + 0x2fb2), (0x401070, 0x40107b + 0x2faa)]);
    }

    #[test]
    fn a_got_slot_covers_its_eight_bytes() {
        let sym = |n: &str| Held::Symbol(n.to_string(), 0);
        let plt = Plt { got: vec![GotSlot { addr: 0x3fd8, held: sym("malloc") }, GotSlot { addr: 0x3fe8, held: Held::Ifunc(0x1139) }], ..Default::default() };
        assert_eq!(plt.got_slot(0x3fd7), None);
        assert_eq!(plt.got_slot(0x3fd8).map(|g| &g.held), Some(&sym("malloc")));
        assert_eq!(plt.got_slot(0x3fdf).map(|g| g.addr), Some(0x3fd8));
        // The slot between the two has no relocation.
        assert_eq!(plt.got_slot(0x3fe0), None);
        assert_eq!(plt.got_slot(0x3fef).map(|g| &g.held), Some(&Held::Ifunc(0x1139)));
        assert_eq!(plt.got_slot(0x3ff0), None);
        assert_eq!(Plt::default().got_slot(0), None);
    }
}
