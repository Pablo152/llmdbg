//! The experiment text: statements, spans, probe references and errors.

use ldb_probe::spec::{self, bytes, is_empty, parse, Spec};
use ldb_probe::{LOC_ADDR, LOC_FUNC, LOC_LINE, LOC_SYSCALL, NO_PROBE};

fn ok(t: &str) -> Spec {
    match parse(t.as_bytes()) {
        Ok(s) => s,
        Err(e) => panic!("{t:?}: {e:?} at {:?}", &t[e.start as usize..e.end as usize]),
    }
}

fn s<'a>(t: &'a str, sp: spec::Span) -> &'a str {
    std::str::from_utf8(bytes(t.as_bytes(), sp)).unwrap()
}

fn fails(t: &str, kind: u8) -> String {
    match parse(t.as_bytes()) {
        Ok(_) => panic!("{t:?} parsed"),
        Err(e) => {
            assert_eq!(e.kind, kind, "{t:?}: {e:?}");
            assert!(e.start <= e.end && e.end as usize <= t.len(), "{t:?}: {e:?}");
            t[e.start as usize..e.end as usize].to_string()
        }
    }
}

#[test]
fn full_example() {
    let t = "probe walk as w\n  if n > 3\n  capture it->key, n\n  backtrace 6\n  limit 100\nprobe prog.c:40\n  capture total\nstop after 50 hits of w or when total < 0 at p2 or after 1000 hits\n";
    let sp = ok(t);
    assert_eq!(sp.n, 2);
    let w = sp.probes[0];
    assert_eq!(w.kind, LOC_FUNC);
    assert_eq!(s(t, w.loc), "walk");
    assert_eq!(s(t, w.name), "w");
    assert_eq!(s(t, w.cond), "n > 3");
    assert_eq!(w.ncaps, 2);
    assert_eq!(s(t, w.caps[0]), "it->key");
    assert_eq!(s(t, w.caps[1]), "n");
    assert_eq!(w.depth, 6);
    assert_eq!(w.limit, 100);
    assert_eq!(s(t, w.stmt), "probe walk as w");
    let p2 = sp.probes[1];
    assert_eq!(p2.kind, LOC_LINE);
    assert_eq!(s(t, p2.loc), "prog.c");
    assert_eq!(p2.line, 40);
    assert!(is_empty(p2.name) && is_empty(p2.cond));
    assert_eq!(s(t, p2.caps[0]), "total");
    assert_eq!(sp.after_of[0], 50);
    assert_eq!(sp.after_of[1], 0);
    assert_eq!(sp.after, 1000);
    assert_eq!(sp.nwhen, 1);
    assert_eq!(s(t, sp.when[0]), "total < 0");
    assert_eq!(sp.when_at[0], 1);
    assert!(!sp.run_on);
}

#[test]
fn one_line_and_forms() {
    let t = "probe at add; where a > 1 ; capture a, b; bt; stop after 3 hits or at crash";
    let sp = ok(t);
    assert_eq!(sp.n, 1);
    assert_eq!(s(t, sp.probes[0].loc), "add");
    assert_eq!(s(t, sp.probes[0].cond), "a > 1");
    assert_eq!(sp.probes[0].depth, 8);
    assert_eq!(sp.after, 3);
    assert!(sp.run_on);
    let t = "probe *0x401136\nprobe * add+4 as plus\nprobe geo::Rect::area\nprobe src/a.c:29 as l\nprobe syscall write";
    let sp = ok(t);
    assert_eq!(sp.n, 5);
    assert_eq!((sp.probes[0].kind, s(t, sp.probes[0].loc)), (LOC_ADDR, "0x401136"));
    assert_eq!((sp.probes[1].kind, s(t, sp.probes[1].loc), s(t, sp.probes[1].name)), (LOC_ADDR, "add+4", "plus"));
    assert_eq!((sp.probes[2].kind, s(t, sp.probes[2].loc)), (LOC_FUNC, "geo::Rect::area"));
    assert_eq!((sp.probes[3].kind, s(t, sp.probes[3].loc), sp.probes[3].line), (LOC_LINE, "src/a.c", 29));
    assert_eq!((sp.probes[4].kind, s(t, sp.probes[4].loc)), (LOC_SYSCALL, "write"));
    // `stop crash`, `stop exit`, `stop on exit`.
    assert!(ok("probe f\nstop crash").run_on);
    assert!(ok("probe f\nstop on exit").run_on);
    // No stop at all.
    let sp = ok("probe f");
    assert_eq!((sp.after, sp.nwhen, sp.run_on), (0, 0, false));
}

#[test]
fn comments_quotes_and_splitting() {
    let t = "# watch the parser\nprobe lex # the lexer\n  capture c == ';', s[\"a,b\"], f[(1, 2)]\n  capture x # more\n";
    let sp = ok(t);
    assert_eq!(sp.n, 1);
    let p = sp.probes[0];
    assert_eq!(s(t, p.loc), "lex");
    assert_eq!(p.ncaps, 4);
    assert_eq!(s(t, p.caps[0]), "c == ';'");
    assert_eq!(s(t, p.caps[1]), "s[\"a,b\"]");
    assert_eq!(s(t, p.caps[2]), "f[(1, 2)]");
    assert_eq!(s(t, p.caps[3]), "x");
    // `or` inside an expression's brackets and `||` do not split a stop.
    let t = "probe f\nstop when (a or b) || c at p1 or after 2";
    let sp = ok(t);
    assert_eq!(s(t, sp.when[0]), "(a or b) || c");
    assert_eq!(sp.when_at[0], 0);
    assert_eq!(sp.after, 2);
    // `at` that is not followed by a probe stays in the expression.
    let t = "probe f\nstop when at > 3";
    let sp = ok(t);
    assert_eq!(s(t, sp.when[0]), "at > 3");
    assert_eq!(sp.when_at[0], NO_PROBE);
    // Two `after` limits: the smaller wins.
    assert_eq!(ok("probe f\nstop after 9\nstop after 4 hits").after, 4);
    // Names are resolved wherever the probe is defined.
    let t = "stop after 2 of late\nprobe f\nprobe g as late";
    assert_eq!(ok(t).after_of[1], 2);
}

#[test]
fn errors() {
    use spec::*;
    fails("", E_NO_PROBES);
    fails("# nothing\n\n", E_NO_PROBES);
    assert_eq!(fails("capture x\nprobe f", E_NO_PROBE), "capture x");
    assert_eq!(fails("probe f\nwatch x", E_UNKNOWN), "watch");
    fails("probe f\ncapture c == ';\n", E_QUOTE);
    fails("probe f\ncapture a, b, c, d, e, f, g, h, i, j, k", E_TOO_MANY_CAPS);
    fails("probe f\ncapture a,, b", E_NO_EXPR);
    fails("probe f\nif", E_NO_EXPR);
    fails("probe f\nif a\nif b", E_DUPLICATE);
    assert_eq!(fails("probe f\nstop after 3 of p2", E_UNKNOWN_PROBE), "p2");
    fails("probe f\nstop when x at nobody", E_UNKNOWN_PROBE);
    fails("probe f as a\nprobe g as a", E_DUPLICATE);
    fails("probe f as p3", E_BAD_NAME);
    fails("probe f\nstop sometimes", E_BAD_STOP);
    fails("probe f\nstop after", E_NUMBER);
    fails("probe f\nstop after 99999999999999999999999", E_NUMBER);
    fails("probe f\nbacktrace 0", E_DEPTH);
    fails("probe f\nbt 65", E_DEPTH);
    fails("probe f\nlimit 0", E_NUMBER);
    fails("probe", E_NO_LOCATION);
    fails("probe *", E_NO_LOCATION);
    fails("probe f:0", E_NUMBER);
    fails(&"probe f\n".repeat(9), E_TOO_MANY_PROBES);
    fails("probe f\nstop when a\nstop when b\nstop when c\nstop when d\nstop when e", E_TOO_MANY_WHEN);
    fails(&"x".repeat(ldb_probe::MAX_SPEC + 1), E_TOO_LONG);
}

#[test]
fn watch_probes_and_set_actions() {
    use ldb_probe::{LOC_WATCH, MAX_SETS, WATCH_DEPTH};
    let t = "probe watch ((struct node *)0x4ace20)->refs as refs; capture $rip\nprobe stops.cpp:20; set timers.firing_ = 1; set f.code[122].a = 124\nprobe watch g; bt 2";
    let sp = ok(t);
    assert_eq!(sp.n, 3);
    let w = sp.probes[0];
    assert_eq!(w.kind, LOC_WATCH);
    assert_eq!(s(t, w.loc), "((struct node *)0x4ace20)->refs");
    assert_eq!(s(t, w.name), "refs");
    assert_eq!(w.depth, WATCH_DEPTH);
    assert_eq!(w.nsets, 0);
    let b = sp.probes[1];
    assert_eq!(b.kind, LOC_LINE);
    assert_eq!(b.nsets, 2);
    assert_eq!(s(t, b.sets[0]), "timers.firing_ = 1");
    assert_eq!(s(t, b.sets[1]), "f.code[122].a = 124");
    assert_eq!(b.depth, 0);
    assert_eq!(sp.probes[2].depth, 2);
    fails("probe f; set", spec::E_NO_EXPR);
    assert_eq!(fails("set x = 1", spec::E_NO_PROBE), "set x = 1");
    let many: String = (0..=MAX_SETS).map(|i| format!("; set x = {i}")).collect();
    fails(&format!("probe f{many}"), spec::E_TOO_MANY_SETS);
    // `watch` alone is a function name (as `syscall` and `signal` are).
    assert_eq!(ok("probe watch").probes[0].kind, LOC_FUNC);
    assert_eq!(ok("probe watch as w2").probes[0].kind, LOC_FUNC);
}
