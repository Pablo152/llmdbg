//! Throughput on the largest compressed debug section of the gcc build.
//! Ignored by default; run in release mode:
//!
//! `cargo test --release -p ldb-inflate --test throughput -- --ignored --nocapture`

mod common;

use std::time::Instant;

use common::*;
use ldb_elf::consts::*;
use ldb_elf::Elf;

#[test]
#[ignore]
fn throughput() {
    let Some(b) = builds() else {
        eprintln!("gcc missing or failed; skipping");
        return;
    };
    let data = std::fs::read(&b.exe_zlib).unwrap();
    let elf = Elf::parse(&data).unwrap();
    let mut best: Option<(String, ldb_elf::CompressionHeader, &[u8])> = None;
    for i in 0..elf.section_count() {
        let sh = elf.section(i).unwrap();
        if let Some(ch) = elf.compression_header(&sh).unwrap() {
            let name = String::from_utf8_lossy(elf.section_name(&sh).unwrap()).into_owned();
            if best
                .as_ref()
                .map(|b| b.1.ch_size < ch.ch_size)
                .unwrap_or(true)
            {
                best = Some((name, ch, &elf.section_data(&sh).unwrap()[CHDR_SIZE..]));
            }
        }
    }
    let (name, ch, body) = best.unwrap();
    let size = ch.ch_size as usize;
    let mut out = vec![0u8; size];
    let runs = 10;
    let mut times = Vec::new();
    for _ in 0..runs {
        let t = Instant::now();
        ldb_inflate::zlib_decompress(body, &mut out).unwrap();
        times.push(t.elapsed().as_secs_f64());
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mb = size as f64 / 1e6;
    eprintln!(
        "{name}: {} compressed bytes -> {size} bytes; {runs} runs: best {:.1} MB/s, median {:.1} MB/s (MB = 10^6 bytes of output)",
        body.len(),
        mb / times[0],
        mb / times[runs / 2]
    );
    // Adler-32 alone, for the share of the time it takes.
    let t = Instant::now();
    let a = ldb_inflate::adler32(&out);
    let at = t.elapsed().as_secs_f64();
    eprintln!("adler32 alone: {:.1} MB/s ({a:08x})", mb / at);

    // Python's zlib on the same stream, for comparison.
    let script = format!(
        "import zlib, time\nd = open('{}', 'rb').read()[{}:{}]\nbest = 1e9\nfor _ in range({runs}):\n    t = time.perf_counter(); zlib.decompress(d); best = min(best, time.perf_counter() - t)\nprint('python zlib (%s): best %.1f MB/s' % (zlib.ZLIB_RUNTIME_VERSION, {size} / 1e6 / best))\n",
        b.exe_zlib.display(),
        body.as_ptr() as usize - data.as_ptr() as usize,
        body.as_ptr() as usize - data.as_ptr() as usize + body.len(),
    );
    if let Ok(o) = std::process::Command::new("python3")
        .args(["-I", "-c", &script])
        .output()
    {
        eprint!("{}", String::from_utf8_lossy(&o.stdout));
    }
}
