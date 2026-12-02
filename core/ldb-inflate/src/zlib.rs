//! The zlib wrapper (RFC 1950): a two-byte header, a raw DEFLATE stream, and
//! the Adler-32 of the uncompressed data, big-endian.

use crate::adler::adler32;
use crate::inflate::inflate;
use crate::Error;
use ldb_bytes::read;

/// Checks a zlib header `cmf`, `flg`: method 8 (deflate), window at most
/// 32 KiB, header check bits correct, no preset dictionary.
// `%` is modeled by Aeneas; `is_multiple_of` has not been tried.
#[allow(clippy::manual_is_multiple_of)]
pub fn check_header(cmf: u8, flg: u8) -> Result<(), Error> {
    if cmf & 0x0f != 8 || cmf >> 4 > 7 {
        return Err(Error::BadZlibHeader);
    }
    if ((cmf as u32) * 256 + flg as u32) % 31 != 0 {
        return Err(Error::BadZlibHeader);
    }
    if flg & 0x20 != 0 {
        return Err(Error::PresetDictionary);
    }
    Ok(())
}

/// Reads a big-endian `u32` at `off`.
pub fn u32_be(input: &[u8], off: usize) -> Result<u32, Error> {
    match read::range_end(input, off, 4) {
        Ok(_) => {
            let b0 = input[off] as u32;
            let b1 = input[off + 1] as u32;
            let b2 = input[off + 2] as u32;
            let b3 = input[off + 3] as u32;
            Ok((b0 << 24) | (b1 << 16) | (b2 << 8) | b3)
        }
        Err(_) => Err(Error::Truncated),
    }
}

/// Decompresses the zlib stream at the start of `input` into `out`, which
/// it must fill exactly, and checks the Adler-32 trailer. Returns the number
/// of input bytes the stream occupies; bytes after it are not looked at.
///
/// This is the entry point for ELF sections with `ch_type ==
/// ELFCOMPRESS_ZLIB`: `input` is the section data after the compression
/// header and `out` has `ch_size` bytes.
pub fn zlib_decompress(input: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    if input.len() < 2 {
        return Err(Error::Truncated);
    }
    check_header(input[0], input[1])?;
    let n = inflate(&input[2..], out)?;
    let trailer = 2 + n;
    let expected = u32_be(input, trailer)?;
    if expected != adler32(out) {
        return Err(Error::ChecksumMismatch);
    }
    Ok(trailer + 4)
}
