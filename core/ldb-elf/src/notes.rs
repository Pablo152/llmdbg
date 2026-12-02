//! Notes (`SHT_NOTE` sections and `PT_NOTE` segments) and the GNU build ID.
//!
//! A note area is a sequence of records: a 12-byte header (`namesz`, `descsz`,
//! `type`), the name, padding, the descriptor, padding. Padding is to 4 bytes,
//! or to 8 bytes in areas aligned to 8 (as GNU property notes are).

use crate::consts::*;
use crate::{Elf, Error};
use ldb_bytes::read;

/// One note record, borrowing from the note area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note<'a> {
    pub n_type: u32,
    /// The owner name, without its terminating zero byte.
    pub name: &'a [u8],
    pub desc: &'a [u8],
}

/// The padding of a note area whose section or segment has alignment
/// `align`: 8 if `align` is 8, otherwise 4.
pub fn note_align(align: u64) -> usize {
    if align == 8 {
        8
    } else {
        4
    }
}

/// Rounds `x` up to a multiple of `align`, which is 4 or 8 (anything else is
/// treated as 4).
fn align_up(x: usize, align: usize) -> Result<usize, Error> {
    let a: usize = if align == 8 { 8 } else { 4 };
    let rem = x % a;
    if rem == 0 {
        Ok(x)
    } else {
        match x.checked_add(a - rem) {
            Some(v) => Ok(v),
            None => Err(Error::BadNote),
        }
    }
}

/// The layout of one note record: its type and where its parts lie in the
/// note area. Holds no borrows, so loops can carry it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteHeader {
    pub n_type: u32,
    /// Offset and size of the name, terminating zero byte included.
    pub name_off: usize,
    pub namesz: usize,
    /// Offset and size of the descriptor.
    pub desc_off: usize,
    pub descsz: usize,
    /// Offset of the next note, at most the size of the area.
    pub next: usize,
}

/// Reads and checks the header of the note at `off` in the note area `data`:
/// the name and descriptor must lie inside the area.
///
/// The padding after the last note may be missing; `next` is then the end of
/// the area.
pub fn note_header_at(data: &[u8], off: usize, align: usize) -> Result<NoteHeader, Error> {
    let name_off = match read::range_end(data, off, NHDR_SIZE) {
        Ok(e) => e,
        Err(_) => return Err(Error::BadNote),
    };
    let namesz = read::u32_le(data, off)? as usize;
    let descsz = read::u32_le(data, off + 4)? as usize;
    let n_type = read::u32_le(data, off + 8)?;
    let name_end = match read::range_end(data, name_off, namesz) {
        Ok(e) => e,
        Err(_) => return Err(Error::BadNote),
    };
    let desc_off_raw = align_up(name_end, align)?;
    // With an empty descriptor, the padding after the name may be missing
    // at the end of the area.
    let desc_off = if descsz == 0 && desc_off_raw > data.len() {
        data.len()
    } else {
        desc_off_raw
    };
    let desc_end = match read::range_end(data, desc_off, descsz) {
        Ok(e) => e,
        Err(_) => return Err(Error::BadNote),
    };
    let next_raw = align_up(desc_end, align)?;
    let next = if next_raw > data.len() {
        data.len()
    } else {
        next_raw
    };
    Ok(NoteHeader {
        n_type,
        name_off,
        namesz,
        desc_off,
        descsz,
        next,
    })
}

/// Reads the note at `off` in the note area `data`. Returns the note and the
/// offset of the next one, or `None` if `off` is the end of the area.
pub fn note_at(data: &[u8], off: usize, align: usize) -> Result<Option<(Note<'_>, usize)>, Error> {
    if off == data.len() {
        return Ok(None);
    }
    let h = note_header_at(data, off, align)?;
    let name_raw = read::sub(data, h.name_off, h.namesz)?;
    let name = if h.namesz > 0 && h.namesz == name_raw.len() && name_raw[h.namesz - 1] == 0 {
        &name_raw[..h.namesz - 1]
    } else {
        name_raw
    };
    let desc = read::sub(data, h.desc_off, h.descsz)?;
    let note = Note {
        n_type: h.n_type,
        name,
        desc,
    };
    Ok(Some((note, h.next)))
}

/// True if `name` is the owner name "GNU", with or without its terminating
/// zero byte.
pub fn is_gnu(name: &[u8]) -> bool {
    if name.len() == 3 || (name.len() == 4 && name[3] == 0) {
        name[0] == b'G' && name[1] == b'N' && name[2] == b'U'
    } else {
        false
    }
}

/// True if the note described by `h` is a GNU build ID note.
fn is_build_id(data: &[u8], h: NoteHeader) -> bool {
    if h.n_type != NT_GNU_BUILD_ID {
        return false;
    }
    match read::sub(data, h.name_off, h.namesz) {
        Ok(name) => is_gnu(name),
        Err(_) => false,
    }
}

/// Finds the header of the GNU build ID note in one note area. Stops at the
/// first malformed note.
///
/// The loop returns a borrow-free header and the caller slices the
/// descriptor afterwards: Aeneas failed on loops that return a borrowed
/// value computed in the loop body.
pub fn build_id_note(data: &[u8], align: usize) -> Option<NoteHeader> {
    let mut off: usize = 0;
    while off < data.len() {
        let h = match note_header_at(data, off, align) {
            Ok(h) => h,
            Err(_) => return None,
        };
        if is_build_id(data, h) {
            return Some(h);
        }
        // `next` is always past `off`; the check keeps termination evident.
        if h.next <= off {
            return None;
        }
        off = h.next;
    }
    None
}

/// Finds the GNU build ID in one note area. Stops at the first malformed
/// note.
// A `match` rather than `Result::ok`, which Aeneas does not model.
#[allow(clippy::manual_ok_err)]
pub fn build_id_in(data: &[u8], align: usize) -> Option<&[u8]> {
    match build_id_note(data, align) {
        None => None,
        Some(h) => match read::sub(data, h.desc_off, h.descsz) {
            Ok(d) => Some(d),
            Err(_) => None,
        },
    }
}

impl<'a> Elf<'a> {
    /// The GNU build ID: the descriptor of the first `NT_GNU_BUILD_ID` note
    /// with owner "GNU", searched in `SHT_NOTE` sections and then in
    /// `PT_NOTE` segments. Malformed note areas are skipped.
    pub fn build_id(self) -> Result<Option<&'a [u8]>, Error> {
        let from_sections = self.build_id_in_sections()?;
        if from_sections.is_some() {
            return Ok(from_sections);
        }
        self.build_id_in_segments()
    }

    /// The build ID in section `i`, if it is a note section that holds one.
    fn section_build_id(self, i: usize) -> Result<Option<&'a [u8]>, Error> {
        let sh = self.section(i)?;
        if sh.sh_type != SHT_NOTE {
            return Ok(None);
        }
        match self.section_data(&sh) {
            Ok(d) => Ok(build_id_in(d, note_align(sh.sh_addralign))),
            Err(_) => Ok(None),
        }
    }

    /// The build ID in segment `i`, if it is a note segment that holds one.
    fn segment_build_id(self, i: usize) -> Result<Option<&'a [u8]>, Error> {
        let ph = self.program_header(i)?;
        if ph.p_type != PT_NOTE {
            return Ok(None);
        }
        match self.segment_data(&ph) {
            Ok(d) => Ok(build_id_in(d, note_align(ph.p_align))),
            Err(_) => Ok(None),
        }
    }

    fn build_id_in_sections(self) -> Result<Option<&'a [u8]>, Error> {
        let mut i: usize = 0;
        while i < self.section_count() {
            let id = self.section_build_id(i)?;
            if id.is_some() {
                return Ok(id);
            }
            i += 1;
        }
        Ok(None)
    }

    fn build_id_in_segments(self) -> Result<Option<&'a [u8]>, Error> {
        let mut i: usize = 0;
        while i < self.program_header_count() {
            let id = self.segment_build_id(i)?;
            if id.is_some() {
                return Ok(id);
            }
            i += 1;
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_up_values() {
        assert_eq!(align_up(0, 4), Ok(0));
        assert_eq!(align_up(13, 4), Ok(16));
        assert_eq!(align_up(13, 8), Ok(16));
        assert_eq!(align_up(17, 8), Ok(24));
        // Any other alignment is treated as 4.
        assert_eq!(align_up(5, 3), Ok(8));
        assert_eq!(align_up(usize::MAX, 4), Err(Error::BadNote));
        assert_eq!(align_up(usize::MAX - 3, 4), Ok(usize::MAX - 3));
    }
}
