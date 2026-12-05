//! The caller's output buffer. Every byte of text goes through `put_byte`,
//! which writes only inside the buffer. Positions count the whole text, so
//! a position past the buffer's end means the text was cut there; nothing
//! is ever written past the end.

/// Writes `b` at `pos` if `pos` is inside `out`. Returns the next position
/// (`pos` itself at `usize::MAX`).
pub fn put_byte(out: &mut [u8], pos: usize, b: u8) -> usize {
    if pos < out.len() {
        out[pos] = b;
    }
    match pos.checked_add(1) {
        Some(p) => p,
        None => pos,
    }
}

/// Writes the bytes of `s` from `pos` on.
pub fn put(out: &mut [u8], pos: usize, s: &[u8]) -> usize {
    let mut p = pos;
    let mut i: usize = 0;
    while i < s.len() {
        p = put_byte(out, p, s[i]);
        i += 1;
    }
    p
}

/// Writes `n` spaces.
pub fn put_spaces(out: &mut [u8], pos: usize, n: usize) -> usize {
    let mut p = pos;
    let mut i: usize = 0;
    while i < n {
        p = put_byte(out, p, b' ');
        i += 1;
    }
    p
}

/// The lowercase hex digit for `n` (0-15).
pub fn hex_digit(n: u8) -> u8 {
    if n < 10 {
        b'0' + n
    } else if n < 16 {
        b'a' + (n - 10)
    } else {
        b'?'
    }
}

/// Writes `v` in hex without leading zeros and without `0x` (`0` for 0).
pub fn put_hex_digits(out: &mut [u8], pos: usize, v: u64) -> usize {
    let mut p = pos;
    let mut started = false;
    let mut i: u32 = 0;
    while i < 16 {
        let nib = ((v >> (60 - 4 * i)) & 15) as u8;
        if nib != 0 || started || i == 15 {
            p = put_byte(out, p, hex_digit(nib));
            started = true;
        }
        i += 1;
    }
    p
}

/// Writes `0x` and `v` in hex.
pub fn put_hex(out: &mut [u8], pos: usize, v: u64) -> usize {
    let p = put(out, pos, b"0x");
    put_hex_digits(out, p, v)
}

/// Writes `n` (below 100) in decimal.
pub fn put_dec2(out: &mut [u8], pos: usize, n: u8) -> usize {
    let m = n % 100;
    let p = if m >= 10 {
        put_byte(out, pos, b'0' + m / 10)
    } else {
        pos
    };
    put_byte(out, p, b'0' + m % 10)
}
