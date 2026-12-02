//! Fixed-seed robustness: random bytes, prefix-heavy and escape-led
//! sequences, and every truncation of every instruction found. Nothing may
//! panic, and the results must be consistent:
//!
//! - `Ok(x)`: 1 <= `x.len` <= 15, fits in the input, and the field
//!   positions add up (`opcode_pos < modrm_pos`/`disp_pos`,
//!   `disp_pos + disp_size == imm_pos`, `imm_pos + imm_size == len`);
//! - decoding only the first `x.len` bytes gives the same result (the
//!   decoder never looks past the instruction), and every shorter prefix
//!   gives `Truncated`;
//! - the result does not depend on bytes before `offset`;
//! - the classification functions run on every decoded instruction.

mod common;

use common::Rng;
use ldb_x86::*;

fn check(buf: &[u8], off: usize, stats: &mut [u64; 5]) {
    let r = decode(buf, off);
    match r {
        Ok(x) => {
            stats[0] += 1;
            assert!(x.len >= 1 && x.len <= 15, "{buf:02x?}@{off}: {x:?}");
            assert!(off + x.len <= buf.len());
            assert!(x.opcode_pos < x.len);
            if x.has_modrm {
                assert_eq!(x.modrm_pos, x.opcode_pos + 1);
                assert!(x.disp_pos >= x.modrm_pos + 1);
            } else {
                assert_eq!(x.disp_pos, x.opcode_pos + 1);
            }
            assert_eq!(x.disp_pos + x.disp_size, x.imm_pos);
            assert_eq!(x.imm_pos + x.imm_size, x.len);
            let code = &buf[off..off + x.len];
            assert_eq!(decode(code, 0), Ok(x));
            for k in 0..x.len {
                assert_eq!(decode(&code[..k], 0), Err(Error::Truncated), "{code:02x?} cut at {k}");
            }
            let mut shifted = vec![0x90u8; 3];
            shifted.extend_from_slice(&buf[off..]);
            assert_eq!(decode(&shifted, 3), Ok(x));
            for addr in [0u64, 0x40_1000, u64::MAX - 3, 0xffff_ffff_ffff_0000] {
                let _ = flow(x, addr);
                let _ = memory_operand(x, addr);
            }
            let _ = (mem_access(x), writes_rsp(x), is_rep_string(x), is_nop(x), is_endbr64(x), is_endbr32(x));
        }
        Err(Error::Truncated) => stats[1] += 1,
        Err(Error::TooLong) => stats[2] += 1,
        Err(Error::Invalid) => stats[3] += 1,
        Err(Error::Unsupported) => stats[4] += 1,
    }
}

#[test]
fn random_inputs() {
    let mut rng = Rng(0x0dd_ba11_cafe_f00d);
    let mut stats = [0u64; 5];
    let prefixes = [0x26u8, 0x2e, 0x36, 0x3e, 0x64, 0x65, 0x66, 0x67, 0xf0, 0xf2, 0xf3, 0x40, 0x48, 0x4f];
    let leads: &[&[u8]] = &[&[0x0f], &[0x0f, 0x38], &[0x0f, 0x3a], &[0x0f, 0x0f], &[0xc4], &[0xc5], &[0x62], &[0x8f], &[0xd5]];
    for i in 0..400_000 {
        let n = rng.below(24);
        let mut buf = Vec::with_capacity(n + 4);
        match i % 3 {
            0 => {}
            1 => {
                for _ in 0..rng.below(16) {
                    buf.push(prefixes[rng.below(prefixes.len())]);
                }
            }
            _ => buf.extend_from_slice(leads[rng.below(leads.len())]),
        }
        buf.extend(rng.bytes(n));
        for off in 0..=buf.len() + 1 {
            check(&buf, off, &mut stats);
        }
    }
    // All-zero, all-ones and the empty input.
    for b in [&[][..], &[0u8; 16], &[0xffu8; 16], &[0x66u8; 32]] {
        for off in 0..=b.len() + 2 {
            check(b, off, &mut stats);
        }
    }
    eprintln!(
        "ok {}, truncated {}, too long {}, invalid {}, unsupported {}",
        stats[0], stats[1], stats[2], stats[3], stats[4]
    );
    assert!(stats.iter().all(|&s| s > 0));
}

/// Every one- and two-byte opcode with every ModRM byte and a fixed tail:
/// all 2^16 + 2^16 combinations decode without panicking and consistently.
#[test]
fn exhaustive_two_bytes() {
    let mut stats = [0u64; 5];
    for a in 0..=255u8 {
        for b in 0..=255u8 {
            let buf = [a, b, 0x24, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90, 0xa0, 0xb0, 0xc0, 0xd0];
            check(&buf, 0, &mut stats);
            let buf = [0x0f, a, b, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90, 0xa0, 0xb0, 0xc0, 0xd0];
            check(&buf, 0, &mut stats);
        }
    }
    eprintln!("{stats:?}");
}
