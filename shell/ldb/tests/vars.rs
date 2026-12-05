//! Variables end to end (ldb-scope finds them, ldb-expr locates them against the
//! unwound frame, ldb-fmt renders them): the arguments in `bt` match gdb's backtrace,
//! `args`/`locals`/`print` agree with gdb's `info args`/`info locals`/`print`, and a crash
//! backtrace with arguments fits the default budget (PRD milestone M2).

mod common;

use common::*;

#[test]
fn bt_arguments_match_gdb() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        if !have_gdb() {
            return;
        }
        for p in &progs {
            for (mode, brk) in [(vec!["bp", "3"], Some("add")), (vec!["segv"], None), (vec!["lib", "4"], Some("lib_compute"))] {
                let tag = format!("{} {mode:?}", p.label);
                let l = Ldb::new("vars-bt");
                let mut open = vec!["open", p.path.to_str().unwrap(), "--"];
                open.extend_from_slice(&mode);
                l.ok(&open);
                if let Some(b) = brk {
                    l.ok(&["break", b]);
                }
                l.ok(&["run"]);
                let (_, bt) = l.json(&["bt", "--budget", "100000"]);
                let frames = bt.get("frames").unwrap().as_arr().unwrap().to_vec();
                let g = gdb_at(&p.path, &mode, brk, &["bt"]);
                let glines: Vec<&str> = g.lines().filter(|x| x.starts_with('#')).collect();
                // gdb adds virtual frames for tail calls (from call-site information); the
                // unwinder does not: align the frames by function name.
                let fname = |gl: &str| -> String {
                    let r = gl.split_once("  ").map(|x| x.1).unwrap_or("");
                    let r = r.split_once(" in ").map(|x| x.1).unwrap_or(r);
                    norm(r.split(" (").next().unwrap_or(""))
                };
                let mut gi = 0;
                let mut pairs = Vec::new();
                let gpc = |gl: &str| -> Option<String> {
                    let r = gl.split_once("  ")?.1;
                    let h = r.strip_prefix("0x")?.split(' ').next()?;
                    Some(format!("{:#x}", u64::from_str_radix(h, 16).ok()?))
                };
                for f in &frames {
                    let ours = norm(f.get("func").unwrap().as_str().unwrap());
                    let pc = f.get("pc").unwrap().as_str().unwrap().to_string();
                    while gi < glines.len() && fname(glines[gi]) != ours && gpc(glines[gi]).as_deref() != Some(pc.as_str()) {
                        gi += 1;
                    }
                    assert!(gi < glines.len(), "{tag}: frame {f} not in gdb's bt:\n{g}");
                    pairs.push((f.clone(), glines[gi]));
                    gi += 1;
                }
                assert!(glines.len() - frames.len() <= 2, "{tag}: {g}\n{bt}");
                for (f, gl) in pairs.iter().map(|(f, g)| (f, *g)) {
                    let gargs = gdb_frame_args(gl);
                    if !gl.contains(" at ") {
                        continue; // no debug info: gdb prints `()`, we print nothing
                    }
                    let ours: Vec<(String, String)> = f
                        .get("args")
                        .and_then(|a| a.as_arr())
                        .map(|a| a.iter().map(|x| (x.get("name").unwrap().as_str().unwrap().to_string(), x.get("value").unwrap().as_str().unwrap().to_string())).collect())
                        .unwrap_or_default();
                    assert_eq!(ours.len(), gargs.len(), "{tag}: {gl} vs {f}");
                    for ((on, ov), (gn, gv)) in ours.iter().zip(&gargs) {
                        assert_eq!(on, gn, "{tag}: {gl} vs {f}");
                        // Optimized code: gdb recovers some values through call-site
                        // information we do not use yet; we must then say unavailable,
                        // never show another value.
                        let gap = p.optimized && unavailable(ov) && !unavailable(gv);
                        if gap {
                            eprintln!("{tag}: {on}: gdb {gv}, ours {ov} (call-site value not used yet)");
                        }
                        assert!(gap || same_value(ov, gv), "{tag}: {on}: ours {ov:?} gdb {gv:?}\n{gl}\n{f}");
                    }
                }
            }
        }
    });
}

#[test]
fn args_locals_print_match_gdb() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        if !have_gdb() {
            return;
        }
        par_each(&progs, |p| {
            let tag = p.label.clone();
            let l = Ldb::new("vars-cmds");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "bp", "3"]);
            l.ok(&["break", "add"]);
            l.ok(&["run"]);
            l.ok(&["continue"]);
            let g = gdb_at(&p.path, &["bp", "3"], Some("add"), &["continue", "info args", "up 2", "info locals", "print counter"]);
            let (_, args) = l.json(&["args"]);
            let vals: Vec<(String, String)> = args
                .get("variables")
                .unwrap()
                .as_arr()
                .unwrap()
                .iter()
                .map(|v| (v.get("name").unwrap().as_str().unwrap().to_string(), v.get("value").unwrap().as_str().unwrap().to_string()))
                .collect();
            assert_eq!(vals, vec![("a".to_string(), "1".to_string()), ("b".to_string(), "100".to_string())], "{tag}: {args}");
            assert!(g.contains("a = 1") && g.contains("b = 100"), "{tag}: {g}");
            // main's locals, frame f2 (add < target_fn < main at -O0; at -O2 target_fn tail-calls).
            let (_, bt) = l.json(&["bt"]);
            let main_idx = bt.get("frames").unwrap().as_arr().unwrap().iter().position(|f| f.get("func").and_then(|x| x.as_str()) == Some("main")).unwrap();
            let (_, loc) = l.json(&["locals", "--frame", &format!("f{main_idx}")]);
            for v in loc.get("variables").unwrap().as_arr().unwrap() {
                let name = v.get("name").unwrap().as_str().unwrap();
                let val = v.get("value").unwrap().as_str().unwrap();
                let gline = g.lines().find(|x| x.starts_with(&format!("{name} = "))).unwrap_or_else(|| panic!("{tag}: gdb has no local {name}:\n{g}"));
                let gv = &gline[name.len() + 3..];
                let gap = p.optimized && unavailable(val) && !unavailable(gv);
                if gap {
                    eprintln!("{tag}: {name}: gdb {gv}, ours {val} (call-site value not used yet)");
                }
                assert!(gap || same_value(val, gv), "{tag}: {name}: ours {val:?} gdb {gv:?}");
            }
            let pr = l.ok(&["print", "counter"]);
            let gp = g.lines().find(|x| x.starts_with("$1 = ")).unwrap();
            assert!(pr.has(&format!("counter = {}", &gp[5..])), "{tag}: {} vs {gp}", pr.text);
        });
    });
}

/// A crash backtrace with arguments, in a deep recursion, fits the default budget.
#[test]
fn crash_backtrace_with_arguments_fits_the_budget() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            let l = Ldb::new("vars-budget");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "recurse", "2000"]);
            let r = l.ok(&["run"]);
            assert!(tokens(&r.text) <= 1500);
            assert!(r.has("walk(it=0x18)"), "{}: {}", p.label, r.text);
            let bt = l.ok(&["bt"]);
            assert!(tokens(&bt.text) <= 1500, "{}", bt.text);
            assert!(bt.has("walk(it=0x18)") && bt.has("recurse(n=") && bt.has("(recursion)"), "{}: {}", p.label, bt.text);
        });
    });
}

#[test]
fn cxx_and_aggregates() {
    let inf = need_inferiors!();
    let progs = inf.cxx.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            let l = Ldb::new("vars-cxx");
            l.ok(&["open", p.path.to_str().unwrap()]);
            l.ok(&["break", "geo::Rect::area"]);
            l.ok(&["run"]);
            let a = l.ok(&["args"]);
            assert!(a.has("this = "), "{}: {}", p.label, a.text);
            if !p.optimized {
                let pr = l.ok(&["print", "this", "--frame", "f0"]);
                assert!(pr.has("Rect *) 0x"), "{}: {}", p.label, pr.text);
                l.ok(&["finish"]);
                let loc = l.ok(&["locals"]);
                assert!(loc.has("r = ") && loc.has("w = 3") && loc.has("h = 4"), "{}: {}", p.label, loc.text);
            }
        });
    });
}

/// Elided parts of a value get handles (`#vN`) that `more` and `print --from` resume.
#[test]
fn value_handles_resume_elisions() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        par_each(&progs, |p| {
            let l = Ldb::new("vars-handles");
            l.ok(&["open", p.path.to_str().unwrap(), "--", "segv"]);
            l.ok(&["run"]);
            let pr = l.ok(&["print", "squares"]);
            assert!(pr.has("squares = {0, 1, 4, 9,") && pr.has("225, ...+24#v"), "{}: {}", p.label, pr.text);
            let h = pr.text.split("#v").nth(1).unwrap().split(|c: char| !c.is_ascii_digit()).next().unwrap().to_string();
            let m = l.ok(&["more", &format!("v{h}")]);
            assert!(m.has("{..., 256, 289") && m.has("961, ...+8#v"), "{}: {}", p.label, m.text);
            // Each part names the next, until the end of the array.
            let h2 = m.text.split("#v").nth(1).unwrap().split(|c: char| !c.is_ascii_digit()).next().unwrap().to_string();
            let f = l.ok(&["print", "--from", &format!("v{h2}")]);
            assert!(f.has("1024") && f.has("1521}") && !f.has("#v"), "{}", f.text);
            // A small budget cuts the value itself, with a handle for the rest.
            let small = l.ok(&["print", "squares", "--budget", "150"]);
            assert!(tokens(&small.text) <= 150, "{}", small.text);
            assert!(small.has("cut#v") || small.has("#v"), "{}", small.text);
            let (_, j) = l.json(&["more", &format!("v{h}")]);
            assert!(j.get("head").unwrap().get("value").unwrap().as_str().unwrap().contains("961"), "{j}");
            let e = l.run(&["more", "v9999"]);
            assert_eq!(e.code, 1);
        });
    });
}
