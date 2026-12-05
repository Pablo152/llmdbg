//! `print <expression>` end to end (ldb-cexpr compiled in the frame's unit, evaluated
//! against the stopped process, rendered by ldb-fmt): values against gdb's `print` on the
//! test inferiors, in the frame and in callers; `print <name>` unchanged; errors that
//! point at the column with a `fix:` line; `/x` and `/r`; C++ containers in `print`,
//! `locals`, `args`, `bt` and the stop report (against gdb's libstdc++ printers); C++
//! containers, smart pointers and optionals in expressions (`v[i]`, `p->m`, `*o`, against
//! gdb's libstdc++ xmethods) with their bounds and errors; and the continuation hints: the cut line names `ldb more hN` and a budget that fits all, value
//! handles are named one by one, `next:` lines after `open` and at stops.

mod common;

use common::*;
use ldb_session::json::Json;

/// gdb's `print` results (`$N = value`), in order, with `<symbol>` annotations removed.
fn gdb_prints(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| {
            let l = l.strip_prefix('$')?;
            let (n, v) = l.split_once(" = ")?;
            n.parse::<u32>().ok()?;
            Some(strip_syms(v))
        })
        .collect()
}

/// Removes ` <sym+off>` after addresses (gdb names what a pointer points to).
fn strip_syms(v: &str) -> String {
    let mut out = String::new();
    let mut rest = v;
    while let Some(i) = rest.find(" <") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find('>') {
            Some(j) if !after[..j].contains(' ') || after[..j].contains('+') => rest = &after[j + 1..],
            _ => {
                out.push_str(" <");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Our value of `print expr` (JSON head), or the error message.
fn ours(l: &Ldb, expr: &str, frame: Option<&str>) -> Result<String, String> {
    let mut a = vec!["print", expr];
    if let Some(f) = frame {
        a.extend_from_slice(&["--frame", f]);
    }
    let (code, j) = l.json(&a);
    if code != 0 {
        return Err(j.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or("?").to_string());
    }
    Ok(j.get("head").unwrap().get("value").unwrap().as_str().unwrap().to_string())
}

/// (frame, expression) pairs at the second hit of `add` in `prog bp 3`: add(1, 100) called
/// from target_fn(1) from main.
const EXPRS: &[(Option<&str>, &str)] = &[
    (None, "a + b"),
    (None, "a * 3 - b"),
    (None, "b / 7"),
    (None, "b % 7"),
    (None, "-a"),
    (None, "~a"),
    (None, "!a"),
    (None, "a < b"),
    (None, "a == 1 && b == 100"),
    (None, "a ? b : 0"),
    (None, "counter"),
    (None, "counter + 1"),
    (None, "squares[5]"),
    (None, "squares[3] + squares[4]"),
    (None, "squares[1]@3"),
    (None, "*squares@4"),
    (None, "&squares[2]"),
    (None, "*&squares[2]"),
    (None, "&squares[7] - &squares[2]"),
    (None, "sizeof squares"),
    (None, "sizeof(struct item)"),
    (None, "sizeof(int)"),
    (None, "(char)65"),
    (None, "(unsigned char)-1"),
    (None, "0x7fffffff + 1"),
    (None, "1 << 30"),
    (None, "10 / 3"),
    (None, "-10 % 3"),
    (None, "'a' + 1"),
    (None, "&counter"),
    (None, "*&counter"),
    (None, "$pc == $rip"),
    (None, "$sp == $rsp"),
    (Some("f1"), "i"),
    (Some("f1"), "i + 100"),
    (Some("f1"), "counter + i"),
    (Some("f2"), "n"),
    (Some("f2"), "s"),
    (Some("f2"), "argc"),
    (Some("f2"), "argv[1]"),
    (Some("f2"), "*argv[1]"),
    (Some("f2"), "argv[1][1]"),
    (Some("f2"), "mode[0] == 'b'"),
    (Some("f2"), "n * 2 + argc"),
];

#[test]
fn expressions_match_gdb_print() {
    let inf = need_inferiors!();
    let progs: Vec<Prog> = inf.progs.iter().filter(|p| !p.optimized).cloned().collect();
    with_timeout(300, move || {
        if !have_gdb() {
            return;
        }
        par_each(&progs, |p| {
            let l = Ldb::new("print-gdb");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "bp", "3"]);
            l.ok(&["break", "add"]);
            l.ok(&["run"]);
            l.ok(&["continue"]);
            // gdb at the same stop: frame by frame, as the list goes.
            let mut cmds = vec!["continue".to_string()];
            let mut cur = 0;
            for (f, e) in EXPRS {
                let want: usize = f.map(|x| x[1..].parse().unwrap()).unwrap_or(0);
                // At -O0 target_fn calls add: f1 is target_fn, f2 main, in both debuggers.
                if want != cur {
                    cmds.push(format!("frame {want}"));
                    cur = want;
                }
                cmds.push(format!("print {e}"));
            }
            let cmd_refs: Vec<&str> = cmds.iter().map(|s| s.as_str()).collect();
            let g = gdb_at(&p.path, &["bp", "3"], Some("add"), &cmd_refs);
            let gv = gdb_prints(&g);
            assert_eq!(gv.len(), EXPRS.len(), "{}: gdb answered {} of {}:\n{g}", p.label, gv.len(), EXPRS.len());
            for ((f, e), gval) in EXPRS.iter().zip(&gv) {
                let o = ours(&l, e, *f).unwrap_or_else(|m| panic!("{}: print {e}: {m}", p.label));
                assert!(same_value(&o, gval), "{}: print {e} --frame {f:?}: ours {o:?}, gdb {gval:?}", p.label);
            }
        });
    });
}

#[test]
fn names_print_as_before_and_errors_point_at_the_column() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(120, move || {
        let l = Ldb::new("print-names");
        l.ok(&["open", p.path.to_str().unwrap(), "--", "bp", "3"]);
        l.ok(&["break", "add"]);
        l.ok(&["run"]);
        // A name: the variable's value and where it lives, as before expressions.
        let o = l.ok(&["print", "a"]);
        let lines: Vec<&str> = o.text.lines().collect();
        assert_eq!(lines[0], "a = 0", "{}", o.text);
        assert!(lines[1].starts_with("location "), "{}", o.text);
        let o = l.ok(&["print", "counter"]);
        assert!(o.text.starts_with("counter = 0\nlocation memory 0x"), "{}", o.text);
        let (_, j) = l.json(&["print", "counter"]);
        assert_eq!(j.get("head").unwrap().get("kind").and_then(|k| k.as_str()), Some("global"));
        // An expression: its value, and the address of an lvalue.
        let (_, j) = l.json(&["print", "squares[3]"]);
        let h = j.get("head").unwrap();
        assert_eq!(h.get("value").and_then(|v| v.as_str()), Some("9"));
        assert_eq!(h.get("kind").and_then(|v| v.as_str()), Some("expression"));
        assert!(h.get("location").and_then(|v| v.as_str()).is_some_and(|x| x.starts_with("memory 0x") && x.ends_with("(squares+0xc)")), "{h}");
        // Unquoted words are one expression.
        let o = l.ok(&["print", "a", "+", "b"]);
        assert!(o.text.starts_with("a + b = 100\n"), "{}", o.text);
        // Errors: gdb's message, the expression marked, a fix.
        let e = l.run(&["print", "a + nosuch"]);
        assert_eq!(e.code, 1);
        assert!(e.text.starts_with("error: No symbol \"nosuch\" in current context.\n  a + nosuch\n      ^^^^^^\nfix: ldb locals --frame e1.f0"), "{}", e.text);
        let e = l.run(&["print", "squares[1]->key"]);
        assert!(e.has("error: ") && e.has("fix: ldb print 'squares[1]'"), "{}", e.text);
        let e = l.run(&["print", "a = 3"]);
        assert!(e.has("assignment is not allowed") && e.has("\n  a = 3\n    ^"), "{}", e.text);
        let e = l.run(&["print", "a +"]);
        assert!(e.has("expected a value here") && e.has("fix: quote the expression"), "{}", e.text);
        let e = l.run(&["print", "*(int *)8"]);
        assert!(e.has("Cannot access memory at address 0x8") && e.has("fix: ldb info 0x8"), "{}", e.text);
        // The frame's variables of a caller.
        let o = l.ok(&["print", "i + 1", "--frame", "f1"]);
        assert!(o.text.starts_with("i + 1 = 1\n"), "{}", o.text);
        // Formats.
        let o = l.ok(&["print/x", "b"]);
        assert!(o.text.starts_with("b = 0x64\n"), "{}", o.text);
        let o = l.ok(&["p/x", "squares[4]"]);
        assert!(o.text.starts_with("squares[4] = 0x10\n"), "{}", o.text);
        let o = l.ok(&["print/x", "squares[1]@2"]);
        assert!(o.text.starts_with("squares[1]@2 = {1, 4}\n") && o.has("note: /x shows integers"), "{}", o.text);
        let e = l.run(&["print/q", "a"]);
        assert!(e.has("unknown print format /q"), "{}", e.text);
        // Value handles name the command for each elided part.
        let o = l.ok(&["print", "squares"]);
        assert!(o.has("...+24#v") && o.has("elided: ldb more v") && o.has("(24 more)"), "{}", o.text);
    });
}

/// A C++ container (`std::vector<int *>`) in the stop report, `bt`, `args`, `locals` and
/// `print`, against gdb with its libstdc++ printers.
#[test]
fn cxx_containers_render_everywhere() {
    let inf = need_inferiors!();
    let Some(p) = inf.cxx.iter().find(|p| !p.optimized).cloned() else { return };
    with_timeout(120, move || {
        let l = Ldb::new("print-cxx");
        l.ok(&["open", p.path.to_str().unwrap(), "--", "sum"]);
        let r = l.ok(&["run"]);
        let want = "std::vector of length 3, capacity 3 = {0x";
        let f0 = r.text.lines().find(|x| x.starts_with("f0 ")).unwrap();
        assert!(f0.contains("total<int>(v=@0x") && f0.contains(want) && f0.ends_with(", 0x0}) (tests/inferiors/cxx.cc:16)"), "stop report: {}", r.text);
        let bt = l.ok(&["bt"]);
        assert!(bt.text.lines().any(|x| x.starts_with("f0 ") && x.contains(want)), "{}", bt.text);
        let a = l.ok(&["args"]);
        assert!(a.has("v = (const vector<int*, std::allocator<int*> > &) @0x") && a.has(want), "{}", a.text);
        let lo = l.ok(&["locals", "--frame", "f1"]);
        let v = lo.text.lines().find(|x| x.starts_with("v = ")).unwrap_or_else(|| panic!("{}", lo.text));
        assert!(v.starts_with(&format!("v = {want}")) && v.ends_with(", 0x0}"), "{}", lo.text);
        let pv = ours(&l, "v", Some("f1")).unwrap();
        assert!(pv.starts_with(want), "{pv}");
        // Raw: the members (gdb's print/r).
        let raw = l.ok(&["print/r", "v", "--frame", "f1"]).text;
        assert!(raw.contains("_M_impl") && !raw.contains("std::vector of length"), "{raw}");
        // Elements by index, as with gdb's libstdc++ xmethods; the raw storage too.
        assert_eq!(ours(&l, "*v[1]", Some("f1")).unwrap(), "2");
        assert_eq!(ours(&l, "*v._M_impl._M_start[1]", Some("f1")).unwrap(), "2");
        assert_eq!(ours(&l, "v[2]", Some("f1")).unwrap(), "(int *) 0x0");
        let e = l.run(&["print", "v[3]", "--frame", "f1"]);
        assert!(e.has("index 3 out of range: std::vector of length 3") && e.has("fix: ldb print 'v' (its length and elements)"), "{}", e.text);
        // gdb: the same container contents (element pointers are stack addresses, which
        // differ between the two runs; the null last element and the length agree).
        if have_gdb() {
            let g = gdb_at(&p.path, &["sum"], None, &["bt", "frame 1", "info locals", "print *v._M_impl._M_start[1]", "print *v[1]"]);
            let gf0 = g.lines().find(|x| x.starts_with("#0")).unwrap_or("");
            assert!(gf0.contains("v=std::vector of length 3, capacity 3 = {0x") && gf0.contains(", 0x0})"), "{g}");
            assert!(g.lines().any(|x| x.starts_with("v = std::vector of length 3, capacity 3 = {0x") && x.ends_with(", 0x0}")), "{g}");
            assert!(g.lines().any(|x| x == "$1 = 2") && g.lines().any(|x| x == "$2 = 2"), "{g}");
        }
    });
}

/// `tests/inferiors/containers.cc` built with g++ and clang++ at -O0 (into the test
/// process's directory), stopped at the `return` of `Box::pick`.
fn containers_progs() -> Vec<(String, std::path::PathBuf)> {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inferiors/containers.cc");
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-e2e-containers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut out = Vec::new();
    for cc in ["g++", "clang++"] {
        let exe = dir.join(format!("containers-{cc}"));
        let built = std::process::Command::new(cc).args(["-g", "-O0", "-std=c++20", "-o"]).arg(&exe).arg(&src).output();
        if matches!(built, Ok(ref o) if o.status.success()) {
            out.push((cc.to_string(), exe));
        }
    }
    out
}

/// (ldb's expression, gdb's): C++ containers, smart pointers and optionals in `print`
/// against gdb with libstdc++'s xmethods (`v[i]`, `*p`, `p->m`), or the raw members where
/// gdb has none (strings, optionals).
const CONT_EXPRS: &[(&str, &str)] = &[
    ("g_vi[3]", "g_vi[3]"),
    ("g_vi[1] + g_vi[2]", "g_vi[1] + g_vi[2]"),
    ("g_vi[i]", "g_vi[i]"),
    ("&g_vi[1]", "&g_vi[1]"),
    ("g_vi[1]@3", "g_vi[1]@3"),
    ("g_vp[1]", "g_vp[1]"),
    ("g_vp[1].b", "g_vp[1].b"),
    ("g_vv[2][1]", "g_vv[2][1]"),
    ("g_vv[0]", "g_vv[0]"),
    ("g_vs[1]", "g_vs[1]"),
    ("g_vb[3]", "g_vb[3]"),
    ("g_dq[200]", "g_dq[200]"),
    ("*g_up", "*g_up"),
    ("g_up->a", "g_up->a"),
    ("g_shp->b", "g_shp->b"),
    ("g_s[1]", "g_s._M_dataplus._M_p[1]"),
    ("g_op->a", "g_op._M_payload._M_payload._M_value.a"),
    ("v[1]", "v[1]"),
    ("v[0]@3", "v[0]@3"),
    ("items[i]", "items[i]"),
    ("this->items[4]", "this->items[4]"),
    ("owned->b", "owned->b"),
];

#[test]
fn cxx_container_expressions() {
    let _inf = need_inferiors!();
    with_timeout(300, move || {
        for (cc, exe) in containers_progs() {
            let l = Ldb::new("print-containers");
            l.ok(&["open", exe.to_str().unwrap()]);
            l.ok(&["break", "containers.cc:37"]);
            l.ok(&["run"]);
            let mine: Vec<String> = CONT_EXPRS.iter().map(|(e, _)| ours(&l, e, None).unwrap_or_else(|m| panic!("{cc}: print {e}: {m}"))).collect();
            // A container element is an object in memory: its location is shown.
            let (_, j) = l.json(&["print", "g_vi[3]"]);
            let h = j.get("head").unwrap();
            assert_eq!(h.get("value").and_then(|v| v.as_str()), Some("40"), "{cc}: {h}");
            assert!(h.get("location").and_then(|v| v.as_str()).is_some_and(|x| x.starts_with("memory 0x")), "{cc}: {h}");
            // Out of range, lookup by key, method calls, null pointers: errors that say
            // why, and what to print instead.
            let e = l.run(&["print", "g_vi[5]"]);
            assert!(e.has("error: index 5 out of range: std::vector of length 5\n  g_vi[5]\n  ^^^^^^^") && e.has("fix: ldb print 'g_vi' (its length and elements)"), "{cc}: {}", e.text);
            let e = l.run(&["print", "items[i + 3]"]);
            assert!(e.has("index 5 out of range: std::vector of length 5") && e.has("fix: ldb print 'items'"), "{cc}: {}", e.text);
            let e = l.run(&["print", "g_vi[1]@5"]);
            assert!(e.has("index 5 out of range: std::vector of length 5") && e.has("fix: ldb print 'g_vi'"), "{cc}: {}", e.text);
            let e = l.run(&["print", "g_m[1]"]);
            assert!(e.has("std::map: lookup by key is not supported") && e.has("fix: ldb print 'g_m' (lists its elements)"), "{cc}: {}", e.text);
            let e = l.run(&["print", "g_vi.size()"]);
            assert!(e.has("method calls are not supported") && e.has("fix: ldb print 'g_vi' (a container shows its length and elements"), "{cc}: {}", e.text);
            let e = l.run(&["print", "g_upnull->a"]);
            assert!(e.has("the std::unique_ptr is null: nothing to dereference") && e.has("fix: ldb print 'g_upnull' (its state)"), "{cc}: {}", e.text);
            let e = l.run(&["print", "g_dq[1]@2"]);
            assert!(e.has("x@n needs contiguous elements, and those of a std::deque are not"), "{cc}: {}", e.text);
            // gdb, with libstdc++'s xmethods.
            if have_gdb() {
                let cmds: Vec<String> = CONT_EXPRS.iter().map(|(_, g)| format!("print {g}")).collect();
                let cmd_refs: Vec<&str> = cmds.iter().map(|s| s.as_str()).collect();
                let g = gdb_at(&exe, &[], Some("containers.cc:37"), &cmd_refs);
                let gv = gdb_prints(&g);
                assert_eq!(gv.len(), CONT_EXPRS.len(), "{cc}: gdb answered {} of {}:\n{g}", gv.len(), CONT_EXPRS.len());
                for (((e, _), o), gval) in CONT_EXPRS.iter().zip(&mine).zip(&gv) {
                    // Heap addresses differ between the two runs (`&g_vi[1]`).
                    let both_heap = o.starts_with("(int *) 0x") && gval.starts_with("(int *) 0x");
                    assert!(same_value(o, gval) || both_heap, "{cc}: print {e}: ours {o:?}, gdb {gval:?}");
                }
            }
        }
    });
}

#[test]
fn cut_output_names_more_and_the_budget_for_all() {
    let inf = need_inferiors!();
    let p = inf.progs[0].clone();
    with_timeout(120, move || {
        let l = Ldb::new("print-more");
        let o = l.ok(&["open", p.path.to_str().unwrap(), "--", "recurse", "40"]);
        assert!(o.has("next: ldb run") && o.has("ldb break <function|file:line>") && o.has("ldb help"), "{}", o.text);
        let r = l.ok(&["run"]);
        // A crash: where to look next (f0 has source here), and the new commands.
        assert!(r.has("next: ldb frame f0 (source and variables) | ldb print '<expr>'") && r.has("ldb disas") && r.has("ldb continue (delivers SIGSEGV"), "{}", r.text);
        let c = l.ok(&["mem", "$rsp", "512", "--budget", "150"]);
        let lines: Vec<&str> = c.text.lines().collect();
        let more = lines[lines.len() - 2];
        assert!(more.starts_with("... ") && more.contains(": ldb more h"), "the cut line is last before the status: {}", c.text);
        let budget: usize = more.rsplit("--budget ").next().unwrap().trim_end_matches(')').parse().unwrap();
        // That budget gives the whole answer.
        let all = l.ok(&["mem", "$rsp", "512", "--budget", &budget.to_string()]);
        assert!(!all.has("not shown"), "{}", all.text);
        assert!(tokens(&all.text) <= budget);
        assert_eq!(all.text.lines().filter(|x| x.starts_with("0x")).count(), 32);
        // JSON names it too (for the JSON answer, which is longer).
        let (_, j) = l.json(&["mem", "$rsp", "512", "--budget", "150"]);
        let jb = j.get("more").and_then(|m| m.get("budget_all")).and_then(Json::as_u64).unwrap_or_else(|| panic!("{j}"));
        let (_, whole) = l.json(&["mem", "$rsp", "512", "--budget", &jb.to_string()]);
        assert!(whole.get("more").is_none(), "{whole}");
        assert_eq!(whole.get("lines").and_then(Json::as_arr).map(|a| a.len()), Some(32));
        // The continuation.
        let h = more.split("ldb more ").nth(1).unwrap().split(' ').next().unwrap();
        let m = l.ok(&["more", h]);
        assert!(m.has("(continued from"), "{}", m.text);
        // A breakpoint stop suggests the variables, a step stop the next instructions.
        let l2 = Ldb::new("print-next");
        l2.ok(&["open", p.path.to_str().unwrap(), "--", "bp", "2"]);
        l2.ok(&["break", "add"]);
        let b = l2.ok(&["run"]);
        assert!(b.has("next: ldb frame f0 (source and variables) | ldb print '<expr>'") && b.has("| ldb continue | ldb finish"), "{}", b.text);
        let s = l2.ok(&["stepi"]);
        assert!(s.has("next: ldb stepi [N] | ldb disas | ldb regs"), "{}", s.text);
    });
}
