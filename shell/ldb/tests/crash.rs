//! Crash triage end to end: `run` reports the signal and fault address, and `bt` matches
//! gdb's backtrace (function names, file:line, inlined frames, frames inside libc and
//! inside a shared library), for gcc and clang builds at -O0 and -O2, PIE and non-PIE.

mod common;

use common::*;

/// Runs `prog mode` under ldb and gdb and compares the stop and the backtraces.
fn crash_case(p: &Prog, mode: &[&str], signal: &str, fault: Option<&str>) {
    let tag = format!("{} {mode:?}", p.label);
    let l = Ldb::new(&format!("crash-{}", mode.first().unwrap_or(&"cxx")));
    let mut open = vec!["open", p.path.to_str().unwrap(), "--"];
    open.extend_from_slice(mode);
    l.ok(&open);
    let (code, run) = l.json(&["run", "--deadline", "60"]);
    assert_eq!(code, 0, "{tag}: {run}");
    let stop = run.get("head").and_then(|h| h.get("stop")).unwrap_or_else(|| panic!("{tag}: {run}"));
    assert_eq!(stop.get("signal").and_then(|s| s.as_str()), Some(signal), "{tag}: {run}");
    if let Some(f) = fault {
        assert_eq!(stop.get("fault_addr").and_then(|s| s.as_str()), Some(f), "{tag}: {run}");
    }
    let text = l.ok(&["bt"]);
    assert!(text.status_line().starts_with(&format!("[stopped e1 {signal} in t1")), "{tag}: {}", text.text);
    let (code, bt) = l.json(&["bt", "--budget", "100000"]);
    assert_eq!(code, 0);
    if have_gdb() {
        let g = gdb_bt(&p.path, mode);
        assert!(!g.is_empty(), "{tag}: gdb printed no backtrace");
        compare_bt(&tag, &bt, &g);
    }
}

#[test]
fn null_dereference_matches_gdb() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            crash_case(p, &["segv"], "SIGSEGV", Some("0x18"));
        });
    });
}

#[test]
fn abort_matches_gdb() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            crash_case(p, &["abort"], "SIGABRT", None);
        });
    });
}

/// -O2: the fault is inside inlined code; at -O0 the same source has real frames.
#[test]
fn inlined_frames_match_gdb() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            crash_case(p, &["inline"], "SIGSEGV", Some("0x18"));
            // `info` at the pc shows the whole inline chain, whatever bt shows at f0.
            let l = Ldb::new("inline-info");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "inline"]);
            l.ok(&["run"]);
            let i = l.ok(&["info", "$pc"]);
            if p.optimized {
                assert!(i.has("inl_leaf") && i.has("inl_mid") && i.has("use_inline"), "{}: {}", p.label, i.text);
            }
        });
    });
}

/// A comparator called by libc's qsort crashes: frames inside libc between ours.
#[test]
fn libc_frames_match_gdb() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            crash_case(p, &["qsort"], "SIGSEGV", Some("0x0"));
            let l = Ldb::new("qsort");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "qsort"]);
            l.ok(&["run"]);
            let bt = l.ok(&["bt"]);
            assert!(bt.has("(libc.so.6)") && bt.has("qsort"), "{}: {}", p.label, bt.text);
        });
    });
}

/// The crash is inside a shared library the program links.
#[test]
fn shared_library_crash_matches_gdb() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            crash_case(p, &["lib"], "SIGSEGV", Some("0x0"));
        });
    });
}

#[test]
fn cxx_crash_matches_gdb() {
    let inf = need_inferiors!();
    let progs = inf.cxx.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            crash_case(p, &[], "SIGSEGV", Some("0x0"));
            let l = Ldb::new("cxx");
            l.ok(&["open", p.path.to_str().unwrap()]);
            l.ok(&["run"]);
            let bt = l.ok(&["bt"]);
            assert!(bt.has("geo::detail::crash_here"), "{}: {}", p.label, bt.text);
        });
    });
}

/// AddressSanitizer: a heap use-after-free stops with SIGABRT inside the report, the
/// backtrace reaches main, and the report is in the program output.
#[test]
fn asan_use_after_free() {
    let inf = need_inferiors!();
    let Some(asan) = inf.asan.clone() else {
        eprintln!("no AddressSanitizer: skipping");
        return;
    };
    with_timeout(300, move || {
        let l = Ldb::new("asan");
        l.ok(&["open", asan.to_str().unwrap(), "--", "uaf"]);
        let run = l.ok(&["run", "--deadline", "60"]);
        assert!(run.has("SIGABRT"), "{}", run.text);
        let bt = l.ok(&["bt", "--budget", "100000"]);
        assert!(bt.has(" main") && bt.has("prog.c:"), "{}", bt.text);
        let out = l.ok(&["output"]);
        assert!(out.has("heap-use-after-free"), "{}", out.text);
        if have_gdb() {
            let (_, j) = l.json(&["bt", "--budget", "100000"]);
            compare_bt("asan uaf", &j, &gdb_bt(&asan, &["uaf"]));
        }
    });
}

/// Continuing after a fatal signal delivers it: the process dies with it.
#[test]
fn continue_delivers_the_signal() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(120, move || {
        let l = Ldb::new("deliver");
        l.ok(&["open", p.path.to_str().unwrap(), "--", "segv"]);
        l.ok(&["run"]);
        let c = l.ok(&["continue"]);
        assert!(c.has("killed by SIGSEGV"), "{}", c.text);
        assert!(c.status_line().starts_with("[killed by SIGSEGV at e2"), "{}", c.text);
        let bt = l.run(&["bt"]);
        assert_eq!(bt.code, 1);
        assert!(bt.has("fix: ldb run"), "{}", bt.text);
    });
}

/// Debug sections compressed with zlib are inflated (ldb-inflate); zstd ones are refused
/// with a warning; split DWARF is read from the `.dwo` file (arguments included). The
/// backtrace still has file:line where the line tables are readable.
#[test]
fn compressed_and_split_debug_info() {
    let inf = need_inferiors!();
    let dir = inf.dir.clone();
    with_timeout(300, move || {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inferiors/prog.c");
        for (name, flags, expect) in [
            ("prog-gz-zlib", &["-gz=zlib"][..], "inflated compressed sections"),
            ("prog-gz-zstd", &["-gz=zstd"][..], "zstd"),
            ("prog-split", &["-gsplit-dwarf"][..], "split DWARF: 1/1 skeleton units resolved"),
        ] {
            let out = dir.join(name);
            let ok = std::process::Command::new("gcc")
                .current_dir(&dir)
                .args(["-g", "-O0", "-pthread"])
                .args(flags)
                .arg("-o")
                .arg(&out)
                .arg(&src)
                .arg("-L")
                .arg(&dir)
                .args(["-ldemo", "-Wl,-rpath,$ORIGIN"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                eprintln!("{name}: the compiler cannot build it here; skipped");
                continue;
            }
            let l = Ldb::new(name);
            let o = l.ok(&["open", out.to_str().unwrap(), "--", "segv"]);
            assert!(o.has(expect), "{name}: {}", o.text);
            let r = l.ok(&["run"]);
            assert!(r.has("SIGSEGV") && r.has("walk"), "{name}: {}", r.text);
            if name != "prog-gz-zstd" {
                assert!(r.has("prog.c:29"), "{name}: line info: {}", r.text);
                assert!(r.has("walk(it=0x18)"), "{name}: arguments: {}", r.text);
            }
        }
    });
}
