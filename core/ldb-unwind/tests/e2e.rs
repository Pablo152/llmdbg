//! End-to-end unwinding oracle against gdb.
//!
//! `tests/data/unwind.c` and `unwind.cc` are compiled with gcc and clang
//! (g++ and clang++), at -O0 and -O2, with and without frame pointers, PIE
//! and non-PIE, plus gcc builds whose CFI is only in `.debug_frame`. Each
//! runs under gdb in batch mode (`tests/data/btdump.py`), which stops at
//! deep recursion, a function's first instruction, a comparator called by
//! libc's qsort / std::sort, a SIGUSR1 raised in libc (and a handler running
//! on top of the signal frame), a SIGALRM interrupting user code, a
//! variable-length array, an over-aligned frame, a PLT stub, and libc's
//! `write`. At each stop it writes the module map, gdb's whole backtrace
//! (pc, CFA, registers per frame) and the stack memory.
//!
//! Then, offline, the test unwinds from gdb's frame-0 registers with
//! `ldb_unwind`, answering memory requests from the stack dump (and from the
//! files of file-backed mappings, for code), and section requests from the
//! ELF files on disk (shared libraries included) through the module map.
//! Every produced frame is compared with gdb's frame at the same level: pc,
//! the CFA of the frame below, and every register both sides know. The test
//! fails on any difference in a CFI-produced frame, or if the depth or the
//! end of the backtrace differs.
//!
//! A second pass hides the main executable's CFI (its sections are reported
//! empty), so that its frames go through the fallbacks (entry point,
//! return address at sp, frame pointer); those results are reported, and
//! checked only where a fallback claims a frame in a frame-pointer build.
//!
//! Skips with a message if gdb cannot run a process here, or a compiler is
//! missing.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use ldb_cfi::UnwindContext;
use ldb_elf::Elf;
use ldb_unwind::x86_64::*;
use ldb_unwind::{
    step, Frame, Outcome, Regs, Reply, Request, SectionInfo, Sections, State, Stop, Strategy,
};

// ---------------------------------------------------------------------------
// gdb's dump

#[derive(Debug, Clone)]
struct Map {
    lo: u64,
    hi: u64,
    offset: u64,
    path: String,
}

#[derive(Debug, Clone)]
struct GFrame {
    pc: u64,
    cfa: u64,
    ty: u32,
    name: String,
    regs: Vec<Option<u64>>,
}

#[derive(Debug, Clone, Default)]
struct GStop {
    maps: Vec<Map>,
    frames: Vec<GFrame>,
    why: String,
    mem_lo: u64,
    mem: Vec<u8>,
}

fn hex(s: &str) -> u64 {
    u64::from_str_radix(s, 16).unwrap()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn parse_dump(text: &str) -> Vec<GStop> {
    let mut stops = Vec::new();
    let mut cur = GStop::default();
    for line in text.lines() {
        let w: Vec<&str> = line.split(' ').collect();
        match w[0] {
            "stop" => cur = GStop::default(),
            "map" => {
                let (lo, hi) = w[1].split_once('-').unwrap();
                cur.maps.push(Map {
                    lo: hex(lo),
                    hi: hex(hi),
                    offset: hex(w[3]),
                    path: w.get(6).unwrap_or(&"").to_string(),
                });
            }
            "frame" => cur.frames.push(GFrame {
                pc: hex(w[2]),
                cfa: hex(w[3]),
                ty: w[4].parse().unwrap(),
                name: w[5].to_string(),
                regs: Vec::new(),
            }),
            "regs" => {
                cur.frames.last_mut().unwrap().regs = w[1..]
                    .iter()
                    .map(|r| if *r == "-" { None } else { Some(hex(r)) })
                    .collect()
            }
            "why" => cur.why = w[1].to_string(),
            "mem" => {
                cur.mem_lo = hex(w[1]);
                cur.mem = unhex(w[2]);
            }
            "end" => {
                // gdb shows inlined calls as frames of their own (type
                // INLINE_FRAME, 2), with the registers of the frame that
                // contains them, and may add virtual tail-call frames
                // (TAILCALL_FRAME, 3); expanding those is not the unwinder's
                // job, so only physical frames are compared.
                cur.frames.retain(|f| f.ty != 2 && f.ty != 3);
                stops.push(std::mem::take(&mut cur))
            }
            _ => {}
        }
    }
    stops
}

// ---------------------------------------------------------------------------
// Modules from the ELF files on disk

struct Module {
    data: Vec<u8>,
    bias: u64,
    hdr: Vec<u8>,
    hdr_addr: u64,
    eh: Vec<u8>,
    eh_addr: u64,
    dbg: Vec<u8>,
    /// Function symbols: (link-time start, size).
    funcs: Vec<(u64, u64)>,
}

fn section_bytes(elf: Elf, name: &[u8]) -> (Vec<u8>, u64) {
    match elf.section_index_by_name(name).unwrap() {
        Some(i) => {
            let sh = elf.section(i).unwrap();
            if sh.is_compressed() || sh.sh_type == 8 {
                return (Vec::new(), 0);
            }
            (elf.section_data(&sh).unwrap().to_vec(), sh.sh_addr)
        }
        None => (Vec::new(), 0),
    }
}

fn load_module(path: &str, maps: &[Map]) -> Option<Module> {
    let data = std::fs::read(path).ok()?;
    let elf = Elf::parse(&data).ok()?;
    let lo = maps
        .iter()
        .filter(|m| m.path == path && m.offset == 0)
        .map(|m| m.lo)
        .min()?;
    let mut first_load = None;
    for i in 0..elf.program_header_count() {
        let ph = elf.program_header(i).unwrap();
        if ph.p_type == 1 && ph.p_offset == 0 {
            first_load = Some(ph.p_vaddr);
            break;
        }
    }
    let bias = lo.wrapping_sub(first_load? & !0xfff);
    let (hdr, hdr_addr) = section_bytes(elf, b".eh_frame_hdr");
    let (eh, eh_addr) = section_bytes(elf, b".eh_frame");
    let (dbg, _) = section_bytes(elf, b".debug_frame");
    let mut funcs = Vec::new();
    for t in [elf.symtab().ok().flatten(), elf.dynsym().ok().flatten()]
        .into_iter()
        .flatten()
    {
        for i in 0..t.count() {
            let s = t.symbol(i).unwrap();
            if s.kind() == 2 && s.st_value != 0 {
                funcs.push((s.st_value, s.st_size));
            }
        }
    }
    let data = data.clone();
    Some(Module {
        data,
        bias,
        hdr,
        hdr_addr: hdr_addr.wrapping_add(bias),
        eh,
        eh_addr: eh_addr.wrapping_add(bias),
        dbg,
        funcs,
    })
}

struct World<'a> {
    stop: &'a GStop,
    modules: &'a HashMap<String, Module>,
    /// The main executable's path, whose CFI the fallback pass hides.
    hide: Option<&'a str>,
}

impl<'a> World<'a> {
    fn map_of(&self, addr: u64) -> Option<&'a Map> {
        self.stop.maps.iter().find(|m| m.lo <= addr && addr < m.hi)
    }

    fn read(&self, addr: u64, n: usize) -> Option<Vec<u8>> {
        if let Some(off) = addr.checked_sub(self.stop.mem_lo) {
            let off = off as usize;
            if let Some(b) = self.stop.mem.get(off..off.checked_add(n)?) {
                return Some(b.to_vec());
            }
        }
        // code and read-only data from the file
        let m = self.map_of(addr)?;
        if addr.checked_add(n as u64)? > m.hi {
            return None;
        }
        let module = self.modules.get(&m.path)?;
        let off = (addr - m.lo + m.offset) as usize;
        module.data.get(off..off + n).map(|s| s.to_vec())
    }

    fn sections(&self, pc: u64) -> Option<(&'a Module, SectionInfo, bool)> {
        let m = self.map_of(pc)?;
        let module = self.modules.get(&m.path)?;
        let lpc = pc.wrapping_sub(module.bias);
        let mut info = SectionInfo {
            eh_frame_hdr_addr: module.hdr_addr,
            eh_frame_addr: module.eh_addr,
            has_text_base: false,
            text_base: 0,
            has_data_base: false,
            data_base: 0,
            load_bias: module.bias,
            has_function_start: false,
            function_start: 0,
        };
        for (s, z) in &module.funcs {
            if *s <= lpc && lpc < s + z.max(&1) {
                info.has_function_start = true;
                info.function_start = s.wrapping_add(module.bias);
            }
        }
        let hidden = self.hide == Some(m.path.as_str());
        Some((module, info, hidden))
    }
}

/// One unwind step against the world.
fn unwind(w: &World, frame: Frame, ctx: &mut UnwindContext) -> Outcome {
    let mut st = State::new(frame);
    let mut reply = Reply::None;
    let mut cur: Option<(&Module, bool)> = None;
    for _ in 0..1_000_000 {
        let secs = match cur {
            Some((m, false)) => Sections {
                eh_frame_hdr: &m.hdr,
                eh_frame: &m.eh,
                debug_frame: &m.dbg,
            },
            _ => Sections::none(),
        };
        match step(secs, st, reply, ctx).unwrap() {
            Outcome::Continue(s) => {
                st = s;
                reply = Reply::None;
            }
            Outcome::Need(s, req) => {
                st = s;
                reply = match req {
                    Request::Sections { pc } => match w.sections(pc) {
                        Some((m, info, hidden)) => {
                            cur = Some((m, hidden));
                            Reply::Sections(info)
                        }
                        None => Reply::NoSections,
                    },
                    Request::Memory { addr, size } => match w.read(addr, size as usize) {
                        Some(b) => {
                            let mut v = [0u8; 8];
                            v[..b.len()].copy_from_slice(&b);
                            Reply::Memory(u64::from_le_bytes(v))
                        }
                        None => Reply::Unreadable,
                    },
                    Request::Code { addr } => match w.read(addr, CODE_WINDOW) {
                        Some(b) => Reply::Code(b.try_into().unwrap()),
                        None => Reply::Unreadable,
                    },
                    Request::Expr(_) => Reply::Unreadable,
                };
            }
            other => return other,
        }
    }
    panic!("unwind step did not finish");
}

// ---------------------------------------------------------------------------
// Comparison

const COMPARED: [u64; 8] = [RSP, RBP, RBX, R12, R13, R14, R15, RIP];
const NAMES: [&str; 17] = [
    "rax", "rdx", "rcx", "rbx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11", "r12", "r13",
    "r14", "r15", "rip",
];

#[derive(Default)]
struct Stats {
    stops: usize,
    frames: usize,
    frames_equal: usize,
    regs_equal: usize,
    by_strategy: BTreeMap<String, usize>,
    /// Classes of difference: count and one example.
    diffs: BTreeMap<String, (usize, String)>,
    /// Differences that fail the test.
    failures: Vec<String>,
    end_agrees: usize,
}

impl Stats {
    fn diff(&mut self, class: &str, example: String, fatal: bool) {
        let e = self
            .diffs
            .entry(class.to_string())
            .or_insert((0, example.clone()));
        e.0 += 1;
        if fatal {
            self.failures.push(format!("{class}: {example}"));
        }
    }
    fn add(&mut self, o: Stats) {
        self.stops += o.stops;
        self.frames += o.frames;
        self.frames_equal += o.frames_equal;
        self.regs_equal += o.regs_equal;
        self.end_agrees += o.end_agrees;
        for (k, v) in o.by_strategy {
            *self.by_strategy.entry(k).or_default() += v;
        }
        for (k, (n, ex)) in o.diffs {
            let e = self.diffs.entry(k).or_insert((0, ex));
            e.0 += n;
        }
        self.failures.extend(o.failures);
    }
}

fn gdb_regs(g: &GFrame) -> Regs {
    let mut r = Regs::empty();
    for (i, v) in g.regs.iter().enumerate() {
        if let Some(v) = v {
            r = r.with(i as u64, *v);
        }
    }
    r
}

/// Unwinds one stop and compares with gdb. `strict`: differences fail the
/// test (CFI frames); otherwise they are only counted.
fn check_stop(w: &World, tag: &str, st: &mut Stats, strict_fp: bool) {
    let g = &w.stop.frames;
    st.stops += 1;
    let mut ctx = UnwindContext::new();
    let mut frame = Frame::innermost(gdb_regs(&g[0]));
    let mut n = 0;
    loop {
        let here = format!(
            "{tag} frame {} ({})",
            n + 1,
            g.get(n + 1).map_or("-", |f| f.name.as_str())
        );
        match unwind(w, frame, &mut ctx) {
            Outcome::Done(f) => {
                let strategy = format!("{:?}", f.strategy);
                *st.by_strategy.entry(strategy.clone()).or_default() += 1;
                let cfi = matches!(f.strategy, Strategy::CfiEhFrame | Strategy::CfiDebugFrame);
                let fatal = if w.hide.is_some() {
                    strict_fp && f.strategy == Strategy::FramePointer
                } else {
                    cfi
                };
                let Some(gf) = g.get(n + 1) else {
                    st.diff(
                        &format!("we unwind past gdb's last frame ({strategy})"),
                        format!("{here}: pc {:x?}", f.regs.pc()),
                        fatal,
                    );
                    return;
                };
                st.frames += 1;
                let mut ok = true;
                if f.regs.pc() != Some(gf.pc) {
                    st.diff(
                        &format!("pc differs ({strategy})"),
                        format!("{here}: {:x?} vs gdb {:x}", f.regs.pc(), gf.pc),
                        fatal,
                    );
                    // The rest of the backtrace would only repeat the difference.
                    return;
                }
                if g[n].cfa != 0 && f.callee_cfa != g[n].cfa {
                    ok = false;
                    st.diff(
                        &format!("CFA differs ({strategy}, gdb frame type {})", g[n].ty),
                        format!("{here}: {:x} vs gdb {:x}", f.callee_cfa, g[n].cfa),
                        fatal,
                    );
                }
                for r in COMPARED {
                    let ours = f.regs.get(r);
                    let theirs = gf.regs.get(r as usize).copied().flatten();
                    match (ours, theirs) {
                        (Some(a), Some(b)) if a == b => st.regs_equal += 1,
                        (Some(a), Some(b)) => {
                            ok = false;
                            st.diff(
                                &format!("{} differs ({strategy})", NAMES[r as usize]),
                                format!("{here}: {a:x} vs gdb {b:x}"),
                                fatal,
                            );
                        }
                        (None, Some(_)) => st.diff(
                            &format!(
                                "{} unknown to us, known to gdb ({strategy})",
                                NAMES[r as usize]
                            ),
                            here.clone(),
                            false,
                        ),
                        (Some(_), None) => st.diff(
                            &format!("{} known to us, not to gdb ({strategy})", NAMES[r as usize]),
                            here.clone(),
                            false,
                        ),
                        (None, None) => {}
                    }
                }
                if ok {
                    st.frames_equal += 1;
                }
                frame = f;
                n += 1;
            }
            Outcome::Stop(s) => {
                let last = n + 1 == g.len();
                if last && s == Stop::Outermost && w.stop.why == "outermost" {
                    st.end_agrees += 1;
                } else if last {
                    st.diff(
                        &format!("end: we {s:?}, gdb {}", w.stop.why),
                        here,
                        w.hide.is_none(),
                    );
                } else {
                    st.diff(
                        &format!("we stop early: {s:?}"),
                        format!("{here}, gdb has {} frames", g.len()),
                        w.hide.is_none(),
                    );
                }
                return;
            }
            o => panic!("{o:?}"),
        }
    }
}

fn check_binary(exe: &Path, dump: &str, fp_build: bool, tag: &str) -> (Stats, Stats, usize) {
    let stops = parse_dump(dump);
    let mut modules = HashMap::new();
    for s in &stops {
        for m in &s.maps {
            if m.path.starts_with('/') && !modules.contains_key(&m.path) {
                if let Some(md) = load_module(&m.path, &s.maps) {
                    modules.insert(m.path.clone(), md);
                }
            }
        }
    }
    let exe_path = std::fs::canonicalize(exe)
        .unwrap()
        .to_string_lossy()
        .to_string();
    let mut cfi = Stats::default();
    let mut fb = Stats::default();
    for (i, s) in stops.iter().enumerate() {
        let w = World {
            stop: s,
            modules: &modules,
            hide: None,
        };
        check_stop(
            &w,
            &format!("{tag} stop {i} ({})", s.frames[0].name),
            &mut cfi,
            false,
        );
        let w = World {
            stop: s,
            modules: &modules,
            hide: Some(exe_path.as_str()),
        };
        check_stop(
            &w,
            &format!("{tag} stop {i} ({}) [no exe CFI]", s.frames[0].name),
            &mut fb,
            fp_build,
        );
    }
    (cfi, fb, stops.len())
}

fn gdb_works(dir: &Path) -> bool {
    let src = dir.join("probe.c");
    std::fs::write(&src, "int main(void) { return 0; }\n").unwrap();
    let exe = dir.join("probe");
    let ok = Command::new("cc")
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        return false;
    }
    Command::new("gdb")
        .args(["-nx", "-batch", "-ex", "run"])
        .arg(&exe)
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("exited normally"))
}

#[test]
fn backtraces_against_gdb() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-unwind-e2e");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    if !gdb_works(&root) {
        eprintln!(
            "gdb cannot run a process here (or no C compiler); skipping the end-to-end oracle"
        );
        return;
    }
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let script = data.join("btdump.py");
    let mut jobs: Vec<(String, String, Vec<String>, bool)> = Vec::new();
    for (lang, src, ccs) in [
        ("c", "unwind.c", ["gcc", "clang"]),
        ("cc", "unwind.cc", ["g++", "clang++"]),
    ] {
        for cc in ccs {
            for opt in ["-O0", "-O2"] {
                for fp in ["-fno-omit-frame-pointer", "-fomit-frame-pointer"] {
                    for pie in ["-fPIE -pie", "-fno-pie -no-pie"] {
                        let mut args: Vec<String> = vec![opt.into(), fp.into()];
                        args.extend(pie.split(' ').map(String::from));
                        jobs.push((
                            format!("{lang}: {cc} {opt} {fp} {pie}"),
                            cc.into(),
                            {
                                let mut a = args.clone();
                                a.push(data.join(src).to_string_lossy().into());
                                a
                            },
                            fp == "-fno-omit-frame-pointer",
                        ));
                    }
                }
            }
        }
    }
    // CFI only in .debug_frame
    for opt in ["-O0", "-O2"] {
        jobs.push((
            format!("c: gcc {opt} .debug_frame only"),
            "gcc".into(),
            vec![
                opt.into(),
                "-fno-asynchronous-unwind-tables".into(),
                "-fno-unwind-tables".into(),
                data.join("unwind.c").to_string_lossy().into(),
            ],
            false,
        ));
    }
    let totals = Mutex::new((Stats::default(), Stats::default(), Stats::default(), 0usize));
    let failures = Mutex::new(Vec::<String>::new());
    let skipped = Mutex::new(Vec::<String>::new());
    std::thread::scope(|scope| {
        for (i, (tag, cc, args, fp_build)) in jobs.iter().enumerate() {
            let (root, script, totals, failures, skipped) =
                (&root, &script, &totals, &failures, &skipped);
            scope.spawn(move || {
                let exe = root.join(format!("u{i}"));
                let out = Command::new(cc)
                    .args(["-g", "-gz=none", "-w"])
                    .args(args)
                    .arg("-o")
                    .arg(&exe)
                    .output();
                match out {
                    Ok(o) if o.status.success() => {}
                    _ => {
                        skipped.lock().unwrap().push(tag.clone());
                        return;
                    }
                }
                let dump_path = root.join(format!("u{i}.dump"));
                let g = Command::new("gdb")
                    .args(["-nx", "-batch", "-x"])
                    .arg(script)
                    .arg(&exe)
                    .env("LDB_UNWIND_OUT", &dump_path)
                    .output()
                    .unwrap();
                let dump = std::fs::read_to_string(&dump_path).unwrap_or_default();
                if !dump.contains("\ndone") {
                    failures.lock().unwrap().push(format!(
                        "{tag}: gdb script failed: {}",
                        String::from_utf8_lossy(&g.stderr)
                    ));
                    return;
                }
                let (cfi, fb, n) = check_binary(&exe, &dump, *fp_build, tag);
                let mut f = failures.lock().unwrap();
                f.extend(cfi.failures.iter().cloned());
                f.extend(fb.failures.iter().cloned());
                if n < 7 {
                    f.push(format!("{tag}: only {n} stops"));
                }
                let mut t = totals.lock().unwrap();
                t.0.add(cfi);
                if *fp_build {
                    t.1.add(fb);
                } else {
                    t.2.add(fb);
                }
                t.3 += 1;
            });
        }
    });
    let (cfi, fb_fp, fb_nofp, binaries) = totals.into_inner().unwrap();
    let sk = skipped.into_inner().unwrap();
    if !sk.is_empty() {
        eprintln!("skipped configurations (compiler missing or failed): {sk:?}");
    }
    for (name, s) in [
        ("with CFI", &cfi),
        ("main executable's CFI hidden, frame-pointer builds", &fb_fp),
        ("main executable's CFI hidden, other builds", &fb_nofp),
    ] {
        eprintln!(
            "e2e {name}: {binaries} binaries, {} stops, {} frames compared, {} equal in pc, CFA and every register both know ({} register values equal); backtrace end agrees in {} stops; strategies {:?}",
            s.stops, s.frames, s.frames_equal, s.regs_equal, s.end_agrees, s.by_strategy
        );
        for (k, (n, ex)) in &s.diffs {
            eprintln!("  {n:6}  {k}   e.g. {ex}");
        }
    }
    let f = failures.into_inner().unwrap();
    assert!(f.is_empty(), "{} differences:\n{}", f.len(), f.join("\n"));
}
