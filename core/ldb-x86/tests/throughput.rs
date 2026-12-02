//! Throughput of `decode` + `flow` in a linear sweep over the executable
//! sections of a large library. Ignored by default; run in release mode:
//!
//! `cargo test --release -p ldb-x86 --test throughput -- --ignored --nocapture`

mod common;

use std::path::Path;
use std::time::Instant;

use ldb_x86::{decode, flow, Flow};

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
    let mut best = f64::MAX;
    let mut count = 0u64;
    let mut branches = 0u64;
    for _ in 0..5 {
        let t = Instant::now();
        count = 0;
        branches = 0;
        for s in &secs {
            let mut off = 0;
            while off < s.data.len() {
                match decode(&s.data, off) {
                    Ok(x) => {
                        if !matches!(flow(x, s.addr + off as u64), Flow::Sequential) {
                            branches += 1;
                        }
                        off += x.len;
                    }
                    Err(_) => off += 1,
                }
                count += 1;
            }
        }
        best = best.min(t.elapsed().as_secs_f64());
    }
    eprintln!(
        "{}: {} bytes, {count} instructions ({branches} non-sequential), best of 5: {:.3} s = {:.1} M instructions/s, {:.0} MB/s",
        path.display(),
        bytes,
        best,
        count as f64 / best / 1e6,
        bytes as f64 / best / 1e6
    );
}
