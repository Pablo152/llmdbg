//! zlib (RFC 1950) and raw DEFLATE (RFC 1951) decompression.
//!
//! Made for ELF sections flagged `SHF_COMPRESSED`, whose uncompressed size
//! (`ch_size`) is known before decompressing: the caller provides an output
//! buffer of exactly that size, and decompression fails unless the stream
//! fills it exactly. There is no streaming state across calls.
//!
//! The compressed stream is untrusted. No function here panics: every read
//! and write is bounds-checked, arithmetic on stream values is checked, and
//! malformed input comes back as `Error`. Output never goes past the end of
//! the buffer given.
//!
//! Huffman decoding is table-driven: each code is turned into a two-level
//! lookup table (a root table indexed by the next few input bits, plus
//! subtables for longer codes) stored in a fixed-size array, so a symbol is
//! decoded with one or two table reads.
//!
//! This crate is translated to Lean by Aeneas, so it follows the core rules in
//! `docs/PRD.md` section 7.3 and the notes in `docs/aeneas-notes.md`: plain
//! `while` loops, one loop per function, no iterators or closures. The bit
//! reader's state is a single `usize`, the position in bits from the start of
//! the input, so every loop's progress is a plain number.

pub mod adler;
pub mod bits;
pub mod huffman;
pub mod inflate;
pub mod zlib;

pub use adler::adler32;
pub use inflate::inflate;
pub use zlib::zlib_decompress;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The input is so long that its length in bits does not fit in `usize`.
    InputTooLarge,
    /// The stream ends before its final block, or inside the zlib trailer.
    Truncated,
    /// The zlib header is malformed: compression method other than 8
    /// (deflate), window size above 32 KiB, or failed header check.
    BadZlibHeader,
    /// The zlib header asks for a preset dictionary, which is not supported.
    PresetDictionary,
    /// A block has the reserved block type 3.
    BadBlockType,
    /// A stored block's length does not match its one's complement.
    BadStoredLength,
    /// A dynamic block declares more than 286 literal/length codes or more
    /// than 30 distance codes.
    BadCodeCounts,
    /// A set of code lengths is over-subscribed or incomplete, or a repeat
    /// instruction in a dynamic block header is invalid.
    BadCodeLengths,
    /// A dynamic block's literal/length code has no code for end-of-block.
    MissingEndOfBlock,
    /// The input bits match no code, or decode to a literal/length symbol
    /// above 285 or a distance symbol above 29.
    InvalidSymbol,
    /// A back-reference reaches before the start of the output.
    DistanceTooFar,
    /// The stream produces more bytes than the output buffer holds.
    OutputOverflow,
    /// The stream ends having produced fewer bytes than the output buffer
    /// holds.
    OutputShort,
    /// The Adler-32 checksum in the zlib trailer does not match the output.
    ChecksumMismatch,
}
