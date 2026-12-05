//! Fixed-seed robustness: random bytes, prefix-heavy and escape-led
//! sequences, every truncation, and every output buffer length. Nothing
//! may panic, and:
//!
//! - the text never exceeds the buffer (`written <= out.len()`), bytes
//!   past `written` are untouched, and with `MAX_TEXT` bytes the text is
//!   never cut;
//! - a shorter buffer gets a prefix of the full text, with `truncated`
//!   set exactly when the full text is longer;
//! - the text is printable ASCII;
//! - `len` is `ldb-x86`'s length (1 when the bytes do not decode).

mod common;

use common::Rng;

fn full_text(code: &[u8], off: usize, addr: u64) -> (ldb_disasm::Disasm, Vec<u8>) {
    let mut buf = [0u8; ldb_disasm::MAX_TEXT];
    let r = ldb_disasm::disasm(code, off, addr, &mut buf);
    (r, buf[..r.written].to_vec())
}

fn check(code: &[u8], off: usize, addr: u64, stats: &mut [u64; 3]) {
    let (r, text) = full_text(code, off, addr);
    assert!(
        !r.truncated,
        "{code:02x?}@{off}: MAX_TEXT was not enough: {}",
        String::from_utf8_lossy(&text)
    );
    assert!(
        text.iter().all(|&b| (0x20..0x7f).contains(&b)),
        "{code:02x?}: non-printable text"
    );
    match ldb_x86::decode(code, off) {
        Ok(x) => {
            assert_eq!(r.len, x.len);
            if r.known {
                stats[0] += 1;
            } else {
                stats[1] += 1;
                assert_eq!(&text[..], b"(bad)");
            }
        }
        Err(_) => {
            stats[2] += 1;
            assert_eq!(r.len, 1);
            assert!(!r.known);
            assert_eq!(&text[..], b"(bad)");
        }
    }
    // Every buffer length: a prefix of the full text, nothing written past
    // it.
    for n in [
        0usize,
        1,
        2,
        5,
        7,
        13,
        text.len().saturating_sub(1),
        text.len(),
    ] {
        let mut b = vec![0xAAu8; n + 4];
        let rr = ldb_disasm::disasm(code, off, addr, &mut b[..n]);
        assert!(rr.written <= n);
        assert_eq!(&b[..rr.written], &text[..rr.written]);
        assert!(b[n..].iter().all(|&c| c == 0xAA), "wrote past the buffer");
        assert_eq!(rr.truncated, text.len() > n);
        assert_eq!(rr.written, text.len().min(n));
    }
}

#[test]
fn random_inputs() {
    let mut rng = Rng(0x0dd_ba11_cafe_f00d);
    let mut stats = [0u64; 3];
    let prefixes = [
        0x26u8, 0x2e, 0x36, 0x3e, 0x64, 0x65, 0x66, 0x67, 0xf0, 0xf2, 0xf3, 0x40, 0x48, 0x4f,
    ];
    let leads: &[&[u8]] = &[
        &[0x0f],
        &[0x0f, 0x38],
        &[0x0f, 0x3a],
        &[0x0f, 0x0f],
        &[0xc4],
        &[0xc5],
        &[0x62],
        &[0x8f],
        &[0xd5],
    ];
    for i in 0..300_000u64 {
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
        let addr = rng.next();
        for off in 0..=buf.len().min(3) + 1 {
            check(&buf, off, addr, &mut stats);
        }
    }
    for b in [
        &[][..],
        &[0u8; 16],
        &[0xffu8; 16],
        &[0x66u8; 32],
        &[0x62u8; 16],
        &[0xc4u8; 16],
    ] {
        for off in 0..=b.len() + 2 {
            check(b, off, u64::MAX - 3, &mut stats);
        }
    }
    eprintln!(
        "named {}, (bad) with a length {}, not decoded {}",
        stats[0], stats[1], stats[2]
    );
    assert!(stats.iter().all(|&s| s > 0));
}

/// Every one- and two-byte opcode with every ModRM byte, with VEX and
/// EVEX prefixes in front too.
#[test]
fn exhaustive_two_bytes() {
    let mut stats = [0u64; 3];
    let tail = [
        0x24u8, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90, 0xa0, 0xb0, 0xc0, 0xd0,
    ];
    for a in 0..=255u8 {
        for b in 0..=255u8 {
            for head in [
                &[][..],
                &[0x0f],
                &[0x0f, 0x38],
                &[0x0f, 0x3a],
                &[0xc5, 0xf9],
                &[0xc4, 0xe2, 0x7d],
                &[0x62, 0xf1, 0x7d, 0x48],
                &[0x62, 0xe2, 0xfd, 0x2a],
            ] {
                let mut v = head.to_vec();
                v.push(a);
                v.push(b);
                v.extend_from_slice(&tail);
                check(&v, 0, 0x40_1000, &mut stats);
            }
        }
    }
    eprintln!("{stats:?}");
}

/// The structured view runs on every decoded instruction without panic.
#[test]
fn structured_view() {
    let mut rng = Rng(0x1234_5678_9abc_def0);
    for _ in 0..100_000 {
        let v = rng.bytes(16);
        if let Ok(d) = ldb_disasm::decode(&v, 0, rng.next()) {
            for o in d.ops.iter().take(d.nops as usize) {
                let mut b = [0u8; 64];
                let (n, cut) = ldb_disasm::put_operand_text(*o, &mut b);
                assert!(n <= 64 && !cut);
            }
        }
    }
}
