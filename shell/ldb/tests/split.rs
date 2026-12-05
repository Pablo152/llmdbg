//! Split DWARF end to end: `prog.c` and `cxx.cc` built with gcc and clang with
//! `-gsplit-dwarf` (DWARF 4 and 5, 32-bit and 64-bit DWARF, and packaged into a `.dwp` with
//! GNU `dwp` and `llvm-dwp`) are debugged as the ordinary builds are: the stop pc of
//! `break func` and `break file:line`, and the frames of the backtrace, agree with gdb on
//! the same binaries; the arguments, `args`, `locals` and `print` agree with gdb on the
//! same program built without `-gsplit-dwarf` (identical code), because gdb 17 reads
//! clang's split DWARF 5 location lists as `<optimized out>` (every local of `main` at
//! -O2, where the ordinary build and ldb show the values). A missing or mismatched `.dwo`
//! file is reported by `open`, and the session goes on with the ELF symbols and line
//! tables.

mod common;

use common::*;
use ldb_session::json::Json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

#[derive(Clone, Debug)]
struct Build {
    label: String,
    prog: PathBuf,
    /// The same program built without `-gsplit-dwarf`: gdb's oracle for values.
    twin: PathBuf,
    cxx: Option<PathBuf>,
    optimized: bool,
    /// Packaged into `<prog>.dwp` (the `.dwo` files removed).
    dwp: bool,
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}

fn run_ok(c: &mut Command) -> bool {
    match c.output() {
        Ok(o) if o.status.success() => true,
        Ok(o) => {
            eprintln!("failed: {c:?}\n{}", String::from_utf8_lossy(&o.stderr));
            false
        }
        Err(_) => false,
    }
}

fn inferior(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inferiors").join(name)
}

/// Compiles `prog.c` in `dir` as `out` with `flags`, linked with the shared libdemo.so.
fn build_prog(cc: &str, dir: &Path, root: &Path, out: &str, flags: &[&str]) -> bool {
    run_ok(
        Command::new(cc)
            .current_dir(dir)
            .args(["-g", "-pthread"])
            .args(flags)
            .args(["-o", out])
            .arg(inferior("prog.c"))
            .arg("-L")
            .arg(root)
            .arg("-ldemo")
            .arg(format!("-Wl,-rpath,{}", root.display())),
    )
}

/// The split builds, made once per test process. Each build is in a directory of its own
/// (compiled there, so the `.dwo` names are relative to it).
fn builds() -> &'static (PathBuf, Vec<Build>) {
    static B: OnceLock<(PathBuf, Vec<Build>)> = OnceLock::new();
    B.get_or_init(|| {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-split-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut out = Vec::new();
        if !have("gcc") {
            return (root, out);
        }
        let lib = root.join("libdemo.so");
        if !run_ok(Command::new("gcc").args(["-g", "-O2", "-fPIC", "-shared", "-o"]).arg(&lib).arg(inferior("libdemo.c"))) {
            return (root, out);
        }
        // (label, C compiler, C++ compiler, flags, packager)
        let configs: &[(&str, &str, &str, &[&str], Option<&str>)] = &[
            ("gcc-O0-dwarf5", "gcc", "g++", &["-O0"], None),
            ("gcc-O2-dwarf4", "gcc", "g++", &["-O2", "-gdwarf-4"], None),
            ("gcc-O0-dwarf5-64", "gcc", "g++", &["-O0", "-gdwarf64"], None),
            ("clang-O0-dwarf5", "clang", "clang++", &["-O0"], None),
            ("clang-O2-dwarf4", "clang", "clang++", &["-O2", "-gdwarf-4"], None),
            ("clang-O2-dwarf5-64", "clang", "clang++", &["-O2", "-gdwarf64"], None),
            ("gcc-O0-dwarf4-dwp", "gcc", "g++", &["-O0", "-gdwarf-4"], Some("dwp")),
            ("clang-O2-dwarf5-llvm-dwp", "clang", "clang++", &["-O2"], Some("llvm-dwp")),
        ];
        // Each configuration builds in its own directory: all at once.
        let built = std::sync::Mutex::new(Vec::new());
        par_each(configs, |&(label, cc, cxx, flags, pack)| {
            if !have(cc) || pack.is_some_and(|p| !have(p)) {
                eprintln!("{label}: {cc} or the packager is missing; skipped");
                return;
            }
            let dir = root.join(label);
            std::fs::create_dir_all(&dir).unwrap();
            let split: Vec<&str> = std::iter::once("-gsplit-dwarf").chain(flags.iter().copied()).collect();
            if !build_prog(cc, &dir, &root, "prog", &split) || !build_prog(cc, &dir, &root, "prog-nosplit", flags) {
                eprintln!("{label}: the compiler cannot build it here; skipped");
                return;
            }
            let cxxp = run_ok(Command::new(cxx).current_dir(&dir).args(["-g", "-gsplit-dwarf"]).args(flags).args(["-o", "cxx"]).arg(inferior("cxx.cc"))).then(|| dir.join("cxx"));
            if let Some(p) = pack {
                let mut ok = run_ok(Command::new(p).current_dir(&dir).args(["-e", "prog", "-o", "prog.dwp"]));
                if cxxp.is_some() {
                    ok &= run_ok(Command::new(p).current_dir(&dir).args(["-e", "cxx", "-o", "cxx.dwp"]));
                }
                if !ok {
                    eprintln!("{label}: {p} failed; skipped");
                    return;
                }
                for e in std::fs::read_dir(&dir).unwrap().flatten() {
                    if e.path().extension().is_some_and(|x| x == "dwo") {
                        std::fs::remove_file(e.path()).unwrap();
                    }
                }
            }
            built.lock().unwrap().push(Build { label: label.to_string(), prog: dir.join("prog"), twin: dir.join("prog-nosplit"), cxx: cxxp, optimized: flags.contains(&"-O2"), dwp: pack.is_some() });
        });
        // In the order of `configs`, as when they were built one by one.
        let mut built = built.into_inner().unwrap();
        built.sort_by_key(|b| configs.iter().position(|c| c.0 == b.label));
        out.extend(built);
        (root, out)
    })
}

fn frames(j: &Json) -> Vec<Json> {
    j.get("frames").and_then(|f| f.as_arr()).map(|a| a.iter().filter(|f| f.get("id").is_some()).cloned().collect()).unwrap_or_default()
}

fn s<'a>(j: &'a Json, k: &str) -> &'a str {
    j.get(k).and_then(|v| v.as_str()).unwrap_or("")
}

fn pc_of(gdb: &str) -> Option<u64> {
    let l = gdb.lines().find(|l| l.starts_with("$1 = 0x"))?;
    u64::from_str_radix(&l[7..], 16).ok()
}

/// Every configuration this machine can build was built.
#[test]
fn builds_are_made() {
    let (_, bs) = builds();
    if have("gcc") && have("clang") && have("dwp") && have("llvm-dwp") {
        assert_eq!(bs.len(), 8, "{bs:#?}");
    }
}

/// `open` resolves the split unit (from the `.dwo` file or the package).
#[test]
fn open_reports_split_units() {
    with_timeout(300, || {
        let (_, bs) = builds();
        for b in bs {
            let l = Ldb::new("split-open");
            let o = l.ok(&["open", b.prog.to_str().unwrap()]);
            assert!(o.has("split DWARF: 1/1 skeleton units resolved"), "{}: {}", b.label, o.text);
            assert_eq!(o.has("from the .dwp"), b.dwp, "{}: {}", b.label, o.text);
            assert!(!o.has("warning"), "{}: {}", b.label, o.text);
        }
    });
}

/// At `break add` (second hit): the stop pc agrees with gdb on the split build; the
/// backtrace with arguments, `args`, main's `locals` and `print counter` agree with gdb
/// on the build without `-gsplit-dwarf`.
#[test]
fn split_values_match_gdb() {
    with_timeout(600, || {
        if !have_gdb() {
            return;
        }
        let (_, bs) = builds();
        par_each(bs, |b| {
            let tag = &b.label;
            let p = b.prog.to_str().unwrap();
            let l = Ldb::new("split-vals");
            l.ok(&["open", p, "--", "bp", "3"]);
            l.ok(&["break", "add"]);
            l.ok(&["run"]);
            l.ok(&["continue"]);
            let g = gdb_at(&b.twin, &["bp", "3"], Some("add"), &["continue", "p/x $pc", "bt", "info args", "print counter", "frame function main", "info locals"]);
            let gs = gdb_at(&b.prog, &["bp", "3"], Some("add"), &["continue", "p/x $pc", "bt"]);
            // The twin is the same code: same stop pc.
            assert_eq!(pc_of(&g), pc_of(&gs), "{tag}: the build without -gsplit-dwarf differs\n{g}\n{gs}");
            let (_, bt) = l.json(&["bt", "--budget", "100000"]);
            let fr = frames(&bt);
            let pc = u64::from_str_radix(s(&fr[0], "pc").trim_start_matches("0x"), 16).ok();
            assert_eq!(pc, pc_of(&gs), "{tag}: stop pc\n{gs}\n{bt}");
            // Frames and their arguments (gdb adds tail-call frames: align by name).
            let glines: Vec<&str> = g.lines().filter(|x| x.starts_with('#')).collect();
            let gname = |gl: &str| -> String {
                let r = gl.split_once("  ").map(|x| x.1).unwrap_or("");
                let r = r.split_once(" in ").map(|x| x.1).unwrap_or(r);
                norm(r.split(" (").next().unwrap_or(""))
            };
            let mut gi = 0;
            for f in &fr {
                let name = norm(s(f, "func"));
                while gi < glines.len() && gname(glines[gi]) != name {
                    gi += 1;
                }
                assert!(gi < glines.len(), "{tag}: frame {f} not in gdb's bt:\n{g}");
                let gl = glines[gi];
                gi += 1;
                if !gl.contains(" at ") {
                    continue;
                }
                let line = gl.rsplit_once(':').and_then(|x| x.1.trim().parse::<u64>().ok());
                assert_eq!(f.get("line").and_then(|x| x.as_u64()), line, "{tag}: line of {f} vs {gl}");
                let gargs = gdb_frame_args(gl);
                let ours: Vec<(String, String)> = f
                    .get("args")
                    .and_then(|a| a.as_arr())
                    .map(|a| a.iter().map(|x| (s(x, "name").to_string(), s(x, "value").to_string())).collect())
                    .unwrap_or_default();
                assert_eq!(ours.len(), gargs.len(), "{tag}: {gl} vs {f}");
                for ((on, ov), (gn, gv)) in ours.iter().zip(&gargs) {
                    assert_eq!(on, gn, "{tag}: {gl} vs {f}");
                    let gap = b.optimized && unavailable(ov) && !unavailable(gv);
                    assert!(gap || same_value(ov, gv), "{tag}: {on}: ours {ov:?} gdb {gv:?}\n{gl}\n{f}");
                }
            }
            // args of f0.
            let (_, a) = l.json(&["args"]);
            let vals: Vec<(String, String)> = a.get("variables").unwrap().as_arr().unwrap().iter().map(|v| (s(v, "name").to_string(), s(v, "value").to_string())).collect();
            assert_eq!(vals, vec![("a".to_string(), "1".to_string()), ("b".to_string(), "100".to_string())], "{tag}: {a}");
            assert!(g.contains("a = 1") && g.contains("b = 100"), "{tag}: {g}");
            // print counter (a global of the split unit).
            let pr = l.ok(&["print", "counter"]);
            let gp = g.lines().find(|x| x.starts_with("$2 = ")).unwrap_or_else(|| panic!("{tag}: {g}"));
            assert!(pr.has(&format!("counter = {}", &gp[5..])), "{tag}: {} vs {gp}", pr.text);
            // main's locals.
            let mi = fr.iter().position(|f| s(f, "func") == "main").unwrap_or_else(|| panic!("{tag}: no main in {bt}"));
            let (_, loc) = l.json(&["locals", "--frame", &format!("f{mi}")]);
            let after = g.split("frame function main").nth(1).unwrap_or(&g);
            let vars = loc.get("variables").unwrap().as_arr().unwrap();
            assert!(!vars.is_empty(), "{tag}: no locals: {loc}");
            for v in vars {
                let (name, val) = (s(v, "name"), s(v, "value"));
                let Some(gline) = after.lines().chain(g.lines()).find(|x| x.starts_with(&format!("{name} = "))) else {
                    panic!("{tag}: gdb has no local {name}:\n{g}")
                };
                let gv = &gline[name.len() + 3..];
                let gap = b.optimized && unavailable(val) && !unavailable(gv);
                assert!(gap || same_value(val, gv), "{tag}: {name}: ours {val:?} gdb {gv:?}");
            }
        });
    });
}

/// `break <function>` and `break file:line` stop at the pc gdb stops at.
#[test]
fn split_breakpoints_match_gdb() {
    with_timeout(600, || {
        if !have_gdb() {
            return;
        }
        let (_, bs) = builds();
        let jobs: Vec<(&Build, &str, &str)> = bs
            .iter()
            .flat_map(|b| [("target_fn", "bp"), ("prog.c:75", "bp"), ("prog.c:29", "segv"), ("use_inline", "inline"), ("prog.c:33", "inline")].map(|(loc, mode)| (b, loc, mode)))
            .collect();
        par_each(&jobs, |&(b, loc, mode)| {
            {
                let tag = format!("{} break {loc}", b.label);
                let l = Ldb::new("split-brk");
                l.ok(&["open", b.prog.to_str().unwrap(), "--", mode]);
                let br = l.ok(&["break", loc]);
                assert!(!br.has("pending"), "{tag}: {}", br.text);
                let (_, r) = l.json(&["run"]);
                let g = gdb_at(&b.prog, &[mode], Some(loc), &["p/x $pc"]);
                let fr = frames(&r);
                let pc = fr.first().and_then(|f| u64::from_str_radix(s(f, "pc").trim_start_matches("0x"), 16).ok());
                assert_eq!(pc, pc_of(&g), "{tag}: ours {r}\ngdb {g}");
            }
        });
    });
}

/// C++ split units: qualified names, `this`.
#[test]
fn split_cxx() {
    with_timeout(300, || {
        let (_, bs) = builds();
        for b in bs {
            let Some(cxx) = &b.cxx else { continue };
            let l = Ldb::new("split-cxx");
            let o = l.ok(&["open", cxx.to_str().unwrap()]);
            assert!(o.has("1/1 skeleton units resolved"), "{}: {}", b.label, o.text);
            l.ok(&["break", "geo::Rect::area"]);
            let r = l.ok(&["run"]);
            assert!(r.has("geo::Rect::area"), "{}: {}", b.label, r.text);
            let a = l.ok(&["args"]);
            assert!(a.has("this = "), "{}: {}", b.label, a.text);
            let i = l.ok(&["info", "geo::detail::crash_here"]);
            assert!(i.has("crash_here") && i.has("cxx.cc:20"), "{}: {}", b.label, i.text);
        }
    });
}

/// A `.dwo` file that is missing, or that holds another unit, is reported; the session
/// goes on with ELF symbols and line tables.
#[test]
fn missing_and_mismatched_dwo() {
    with_timeout(300, || {
        let (root, bs) = builds();
        if !bs.iter().any(|b| b.label == "gcc-O0-dwarf5") {
            return;
        }
        let dir = root.join("broken");
        std::fs::create_dir_all(&dir).unwrap();
        // The same program built twice: the second one's .dwo has another DWO id.
        assert!(build_prog("gcc", &dir, root, "p1", &["-O0", "-gsplit-dwarf"]) && build_prog("gcc", &dir, root, "p2", &["-O1", "-gsplit-dwarf"]));
        std::fs::rename(dir.join("p2-prog.dwo"), dir.join("p1-prog.dwo")).unwrap();
        let l = Ldb::new("split-mismatch");
        let o = l.ok(&["open", dir.join("p1").to_str().unwrap(), "--", "segv"]);
        assert!(o.has("1 of 1 split-DWARF units have no usable .dwo file (1 with another DWO id"), "{}", o.text);
        assert!(o.has("p1-prog.dwo") && o.has("DWO id"), "{}", o.text);
        let r = l.ok(&["run"]);
        assert!(r.has("walk") && r.has("prog.c:29"), "{}", r.text);
        drop(l);
        // Missing: removed.
        std::fs::remove_file(dir.join("p1-prog.dwo")).unwrap();
        let l = Ldb::new("split-missing");
        let o = l.ok(&["open", dir.join("p1").to_str().unwrap(), "--", "segv"]);
        assert!(o.has("1 of 1 split-DWARF units have no usable .dwo file (1 not found)"), "{}", o.text);
        assert!(o.has("p1-prog.dwo: not found (tried "), "{}", o.text);
        let r = l.ok(&["run"]);
        assert!(r.has("walk") && r.has("prog.c:29"), "{}", r.text);
        let a = l.run(&["args"]);
        assert_eq!(a.code, 1, "{}", a.text);
    });
}
