//! The dynamic section (`SHT_DYNAMIC`, or the `PT_DYNAMIC` segment).

use crate::consts::*;
use crate::{string_at, Elf, Error};
use ldb_bytes::read;

/// One dynamic entry, as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DynamicEntry {
    pub d_tag: i64,
    /// `d_val` or `d_ptr`; the tag says which.
    pub d_val: u64,
}

/// A dynamic table with the string table its string-valued entries
/// (`DT_NEEDED`, `DT_SONAME`, `DT_RUNPATH`, ...) point into.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DynamicTable<'a> {
    data: &'a [u8],
    strings: &'a [u8],
    count: usize,
}

fn entry_at(data: &[u8], i: usize) -> Result<DynamicEntry, Error> {
    let off = match i.checked_mul(DYN_SIZE) {
        Some(x) => x,
        None => return Err(Error::IndexOutOfRange),
    };
    let _end = read::range_end(data, off, DYN_SIZE)?;
    Ok(DynamicEntry {
        d_tag: read::i64_le(data, off)?,
        d_val: read::u64_le(data, off + 8)?,
    })
}

/// Number of entries up to and including the first `DT_NULL`, or all whole
/// entries if there is none.
fn count_until_null(data: &[u8]) -> usize {
    let slots = data.len() / DYN_SIZE;
    let mut i: usize = 0;
    while i < slots {
        match entry_at(data, i) {
            Ok(e) => {
                if e.d_tag == DT_NULL {
                    return i + 1;
                }
            }
            Err(_) => return i,
        }
        i += 1;
    }
    slots
}

impl<'a> DynamicTable<'a> {
    /// Builds a table over raw entries and a string table.
    pub fn new(data: &'a [u8], strings: &'a [u8]) -> DynamicTable<'a> {
        DynamicTable {
            data,
            strings,
            count: count_until_null(data),
        }
    }

    /// Number of entries, up to and including the terminating `DT_NULL`.
    pub fn count(self) -> usize {
        self.count
    }

    /// Entry `i`.
    pub fn entry(self, i: usize) -> Result<DynamicEntry, Error> {
        if i >= self.count {
            return Err(Error::IndexOutOfRange);
        }
        entry_at(self.data, i)
    }

    /// The string at offset `d_val` in the dynamic string table, for
    /// string-valued entries.
    pub fn string(self, entry: &DynamicEntry) -> Result<&'a [u8], Error> {
        string_at(self.strings, entry.d_val)
    }

    /// The value of the first entry with tag `tag`, if any.
    pub fn find(self, tag: i64) -> Result<Option<u64>, Error> {
        let mut i: usize = 0;
        while i < self.count {
            let e = self.entry(i)?;
            if e.d_tag == tag {
                return Ok(Some(e.d_val));
            }
            i += 1;
        }
        Ok(None)
    }
}

impl<'a> Elf<'a> {
    /// The dynamic table: from the first `SHT_DYNAMIC` section, with strings
    /// from its `sh_link`; otherwise from the `PT_DYNAMIC` segment, with
    /// strings located through `DT_STRTAB` and `DT_STRSZ` and the `PT_LOAD`
    /// segments (empty if they cannot be located). `None` if the file has
    /// neither.
    pub fn dynamic(self) -> Result<Option<DynamicTable<'a>>, Error> {
        if let Some(i) = self.section_index_by_type(SHT_DYNAMIC)? {
            let sh = self.section(i)?;
            let data = self.section_data(&sh)?;
            let str_sh = self.section(sh.sh_link as usize)?;
            if str_sh.sh_type != SHT_STRTAB {
                return Err(Error::WrongSectionType);
            }
            let strings = self.section_data(&str_sh)?;
            return Ok(Some(DynamicTable::new(data, strings)));
        }
        match self.program_header_index_by_type(PT_DYNAMIC)? {
            None => Ok(None),
            Some(j) => {
                let ph = self.program_header(j)?;
                let data = self.segment_data(&ph)?;
                let no_strings = read::sub(data, 0, 0)?;
                let table = DynamicTable::new(data, no_strings);
                let strings = self.dynamic_strings(table)?;
                Ok(Some(DynamicTable::new(data, strings)))
            }
        }
    }

    /// The string table named by `DT_STRTAB` and `DT_STRSZ`, located through
    /// the `PT_LOAD` segments; empty if either tag is missing or the address
    /// is not mapped from the file.
    fn dynamic_strings(self, table: DynamicTable<'a>) -> Result<&'a [u8], Error> {
        let empty = read::sub(self.data(), 0, 0)?;
        let addr = match table.find(DT_STRTAB)? {
            Some(a) => a,
            None => return Ok(empty),
        };
        let size = match table.find(DT_STRSZ)? {
            Some(s) => s,
            None => return Ok(empty),
        };
        let off = match self.vaddr_to_offset(addr)? {
            Some(o) => o,
            None => return Ok(empty),
        };
        match read::sub_u64(self.data(), off, size) {
            Ok(s) => Ok(s),
            Err(_) => Ok(empty),
        }
    }
}

impl core::fmt::Debug for DynamicTable<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DynamicTable")
            .field("count", &self.count)
            .field("strings_len", &self.strings.len())
            .finish()
    }
}
