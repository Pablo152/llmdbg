//! Adler-32 (RFC 1950, section 8.2).

/// The Adler-32 modulus, the largest prime below 2^16.
pub const BASE: u32 = 65521;

/// Most bytes that can be summed before reducing modulo `BASE` without
/// overflowing `u32`, starting from sums below `BASE`: the largest `n` with
/// `255 n (n + 1) / 2 + (n + 1) (BASE - 1) < 2^32` (zlib's `NMAX`).
pub const NMAX: usize = 5552;

/// Adler-32 of `data`.
pub fn adler32(data: &[u8]) -> u32 {
    let (a, b) = adler32_sums(data, 0, 1, 0);
    (b << 16) | a
}

/// Continues the sums `a` and `b` (both below `BASE`) over `data[start..]`.
/// Returns them reduced modulo `BASE`.
pub fn adler32_sums(data: &[u8], start: usize, a: u32, b: u32) -> (u32, u32) {
    let mut off = start;
    let mut s1 = a % BASE;
    let mut s2 = b % BASE;
    while off < data.len() {
        let rest = data.len() - off;
        let n = if rest < NMAX { rest } else { NMAX };
        let (x, y) = sum_run(data, off, off + n, s1, s2);
        s1 = x % BASE;
        s2 = y % BASE;
        off += n;
    }
    (s1, s2)
}

/// Adds `data[start..end]` to the unreduced sums. Requires `end - start <=
/// NMAX`, `end <= data.len()` and `a, b < BASE` for the sums not to overflow.
fn sum_run(data: &[u8], start: usize, end: usize, a: u32, b: u32) -> (u32, u32) {
    let mut i = start;
    let mut s1 = a;
    let mut s2 = b;
    while i < end && i < data.len() {
        s1 += data[i] as u32;
        s2 += s1;
        i += 1;
    }
    (s1, s2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"a"), 0x0062_0062);
        assert_eq!(adler32(b"abc"), 0x024d_0127);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        // Long enough to need several NMAX runs; all 0xff is the worst case
        // for the running sums.
        let v = vec![0xffu8; 3 * NMAX + 17];
        let mut a: u64 = 1;
        let mut b: u64 = 0;
        for &x in &v {
            a = (a + x as u64) % BASE as u64;
            b = (b + a) % BASE as u64;
        }
        assert_eq!(adler32(&v), ((b << 16) | a) as u32);
    }
}
