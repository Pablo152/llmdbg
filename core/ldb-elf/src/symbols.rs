//! Symbol tables (`SHT_SYMTAB` and `SHT_DYNSYM`).

use crate::consts::*;
use crate::{string_at, Elf, Error};
use ldb_bytes::read;

/// One ELF64 symbol, as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbol {
    pub st_name: u32,
    pub st_info: u8,
    pub st_other: u8,
    pub st_shndx: u16,
    pub st_value: u64,
    pub st_size: u64,
}

impl Symbol {
    /// Binding: `STB_LOCAL`, `STB_GLOBAL`, `STB_WEAK`, ...
    pub fn bind(self) -> u8 {
        self.st_info >> 4
    }

    /// Type: `STT_FUNC`, `STT_OBJECT`, ...
    pub fn kind(self) -> u8 {
        self.st_info & 0xf
    }

    /// Visibility: `STV_DEFAULT` (0) to `STV_PROTECTED` (3).
    pub fn visibility(self) -> u8 {
        self.st_other & 0x3
    }
}

/// A symbol table with its linked string table.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SymbolTable<'a> {
    /// Index of the symbol table's section.
    pub section_index: usize,
    data: &'a [u8],
    strings: &'a [u8],
    count: usize,
}

impl<'a> SymbolTable<'a> {
    /// Number of symbols, including the null symbol 0. Trailing bytes that do
    /// not make up a whole entry are ignored.
    pub fn count(self) -> usize {
        self.count
    }

    /// The linked string table.
    pub fn strings(self) -> &'a [u8] {
        self.strings
    }

    /// Symbol `i`.
    pub fn symbol(self, i: usize) -> Result<Symbol, Error> {
        if i >= self.count {
            return Err(Error::IndexOutOfRange);
        }
        let off = match i.checked_mul(SYM_SIZE) {
            Some(x) => x,
            None => return Err(Error::IndexOutOfRange),
        };
        let _end = read::range_end(self.data, off, SYM_SIZE)?;
        Ok(Symbol {
            st_name: read::u32_le(self.data, off)?,
            st_info: read::u8_at(self.data, off + 4)?,
            st_other: read::u8_at(self.data, off + 5)?,
            st_shndx: read::u16_le(self.data, off + 6)?,
            st_value: read::u64_le(self.data, off + 8)?,
            st_size: read::u64_le(self.data, off + 16)?,
        })
    }

    /// The name of a symbol, without its terminating zero byte.
    pub fn symbol_name(self, sym: &Symbol) -> Result<&'a [u8], Error> {
        string_at(self.strings, sym.st_name as u64)
    }
}

impl<'a> Elf<'a> {
    /// The symbol table in section `index`, which must be `SHT_SYMTAB` or
    /// `SHT_DYNSYM` with an `sh_link` to a string table.
    pub fn symbol_table_at(self, index: usize) -> Result<SymbolTable<'a>, Error> {
        let sh = self.section(index)?;
        if sh.sh_type != SHT_SYMTAB && sh.sh_type != SHT_DYNSYM {
            return Err(Error::WrongSectionType);
        }
        if sh.sh_entsize != SYM_SIZE as u64 {
            return Err(Error::BadEntrySize);
        }
        let data = self.section_data(&sh)?;
        let str_sh = self.section(sh.sh_link as usize)?;
        if str_sh.sh_type != SHT_STRTAB {
            return Err(Error::WrongSectionType);
        }
        let strings = self.section_data(&str_sh)?;
        Ok(SymbolTable {
            section_index: index,
            data,
            strings,
            count: data.len() / SYM_SIZE,
        })
    }

    /// The static symbol table (`.symtab`, the first `SHT_SYMTAB` section).
    pub fn symtab(self) -> Result<Option<SymbolTable<'a>>, Error> {
        match self.section_index_by_type(SHT_SYMTAB)? {
            None => Ok(None),
            Some(i) => Ok(Some(self.symbol_table_at(i)?)),
        }
    }

    /// The dynamic symbol table (`.dynsym`, the first `SHT_DYNSYM` section).
    pub fn dynsym(self) -> Result<Option<SymbolTable<'a>>, Error> {
        match self.section_index_by_type(SHT_DYNSYM)? {
            None => Ok(None),
            Some(i) => Ok(Some(self.symbol_table_at(i)?)),
        }
    }
}

impl core::fmt::Debug for SymbolTable<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SymbolTable")
            .field("section_index", &self.section_index)
            .field("count", &self.count)
            .field("strings_len", &self.strings.len())
            .finish()
    }
}
