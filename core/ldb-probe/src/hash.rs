//! FNV-1a, 64 bits: the key of a value's text in the distinct-value tables,
//! and what the shell digests call paths with. Not cryptographic: two texts
//! may collide (then they count as one value), with probability about
//! 2^-64 per pair.

pub const FNV_OFFSET: u64 = 0xcbf29ce484222325;
pub const FNV_PRIME: u64 = 0x100000001b3;

/// The hash of `b`, continuing from `h` (start with `FNV_OFFSET`).
pub fn fnv_from(h: u64, b: &[u8]) -> u64 {
    let mut x = h;
    let mut i = 0;
    while i < b.len() {
        x = (x ^ (b[i] as u64)).wrapping_mul(FNV_PRIME);
        i += 1;
    }
    x
}

/// The hash of `b`.
pub fn fnv(b: &[u8]) -> u64 {
    fnv_from(FNV_OFFSET, b)
}

/// Mixes the 8 bytes of `v` into `h` (little-endian), for digests of
/// numbers (call-path return addresses).
pub fn mix_u64(h: u64, v: u64) -> u64 {
    let mut x = h;
    let mut i = 0;
    while i < 8 {
        x = (x ^ ((v >> (i * 8)) & 0xff)).wrapping_mul(FNV_PRIME);
        i += 1;
    }
    x
}

/// A 64-bit finaliser (MurmurHash3's `fmix64`): spreads the bits of an FNV
/// hash before it is used as a k-minimum-values key, whose estimate needs
/// uniform high bits.
pub fn spread(h: u64) -> u64 {
    let mut x = h;
    x = x ^ (x >> 33);
    x = x.wrapping_mul(0xff51afd7ed558ccd);
    x = x ^ (x >> 33);
    x = x.wrapping_mul(0xc4ceb9fe1a85ec53);
    x ^ (x >> 33)
}
