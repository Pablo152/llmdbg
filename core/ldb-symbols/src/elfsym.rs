//! ELF symbol-table records: the fallback index when a binary has no DWARF
//! (and the source of names for code DWARF does not describe).
//!
//! `elf_symbol` turns symbol `i` of a `.symtab` or `.dynsym` table into an
//! `ElfSymbol` if it is a defined function, object, TLS object or GNU
//! indirect function; `elf_symbols_fill` does a batch.

use crate::*;
use ldb_elf::consts::{SHN_UNDEF, STT_FUNC, STT_GNU_IFUNC, STT_OBJECT, STT_TLS};
use ldb_elf::{Symbol, SymbolTable};

/// True for the symbols the index keeps.
pub fn wanted(s: Symbol) -> bool {
    if s.st_shndx == SHN_UNDEF {
        return false;
    }
    let k = s.kind();
    k == STT_FUNC || k == STT_OBJECT || k == STT_TLS || k == STT_GNU_IFUNC
}

/// Symbol `i` of `t` as a record, or `None` if it is not kept. `dynamic`
/// says whether `t` is `.dynsym` (names in `.dynstr`) or `.symtab` (names
/// in `.strtab`).
pub fn elf_symbol(t: SymbolTable<'_>, i: usize, dynamic: bool) -> Result<Option<ElfSymbol>, Error> {
    let s = match t.symbol(i) {
        Ok(s) => s,
        Err(e) => return Err(elf_err(e)),
    };
    if !wanted(s) {
        return Ok(None);
    }
    let name = match t.symbol_name(&s) {
        Ok(n) => n,
        Err(e) => return Err(elf_err(e)),
    };
    if name.len() > 0xffff_ffff {
        return Err(Error::ValueTooLarge);
    }
    let sec = if dynamic { SEC_DYNSTR } else { SEC_STRTAB };
    let flags = if dynamic { SF_DYNAMIC } else { 0 };
    Ok(Some(ElfSymbol {
        sym_type: s.kind(),
        bind: s.bind(),
        other: s.st_other,
        flags,
        shndx: s.st_shndx,
        address: s.st_value,
        size: s.st_size,
        name: NameRef {
            section: sec,
            offset: s.st_name as u64,
            len: name.len() as u32,
        },
        index: i as u64,
    }))
}

/// Writes the kept symbols from index `start` on into `out`, until `out`
/// is full or the table ends. Returns (records written, next index).
pub fn elf_symbols_fill(
    t: SymbolTable<'_>,
    start: usize,
    dynamic: bool,
    out: &mut [ElfSymbol],
) -> Result<(usize, usize), Error> {
    let mut i = start;
    let mut n: usize = 0;
    while i < t.count() && n < out.len() {
        if let Some(s) = elf_symbol(t, i, dynamic)? {
            out[n] = s;
            n += 1;
        }
        i += 1;
    }
    Ok((n, i))
}
