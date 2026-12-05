//! Throughput of `disasm` (decode, table lookup, operands, text) in a
//! linear sweep over the executable sections of a large library, against
//! `ldb_x86::decode` alone. Ignored by default; run in release mode:
//!
//! `cargo test --release -p ldb-disasm --test throughput -- --ignored --nocapture`

mod common;

use std::path::Path;
use std::time::Instant;

#[test]
#[ignore]
fn throughput() {
    let path = ["/usr/lib64/libLLVM.so.23.1", "/usr/lib64/libc.so.6"]
        .into_iter()
        .map(Path::new)
        .find(|p| p.exists());
    let Some(path) = path else {
        eprintln!("no corpus file; skipping");
        return;
    };
    let secs = common::exec_sections(path);
    let bytes: usize = secs.iter().map(|s| s.data.len()).sum();
    let mut buf = [0u8; ldb_disasm::MAX_TEXT];
    let (mut best_text, mut best_decode) = (f64::MAX, f64::MAX);
    let mut count = 0u64;
    let mut text_bytes = 0u64;
    for _ in 0..3 {
        let t = Instant::now();
        count = 0;
        text_bytes = 0;
        for s in &secs {
            let mut off = 0;
            while off < s.data.len() {
                let r = ldb_disasm::disasm(&s.data, off, s.addr + off as u64, &mut buf);
                text_bytes += r.written as u64;
                off += r.len;
                count += 1;
            }
        }
        best_text = best_text.min(t.elapsed().as_secs_f64());
        let t = Instant::now();
        for s in &secs {
            let mut off = 0;
            while off < s.data.len() {
                off += match ldb_x86::decode(&s.data, off) {
                    Ok(x) => x.len,
                    Err(_) => 1,
                };
            }
        }
        best_decode = best_decode.min(t.elapsed().as_secs_f64());
    }
    eprintln!(
        "{}: {} bytes, {count} instructions, {text_bytes} bytes of text; best of 3: disasm {:.3} s = {:.1} M instructions/s; ldb_x86::decode alone {:.3} s = {:.1} M/s",
        path.display(),
        bytes,
        best_text,
        count as f64 / best_text / 1e6,
        best_decode,
        count as f64 / best_decode / 1e6
    );
}
