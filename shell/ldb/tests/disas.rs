//! `ldb disas` (ldb-disasm's Intel syntax, symbolized by the session) against
//! `objdump -d -M intel` on the test inferiors, function by function; the faulting
//! instruction of a crash report against objdump's text at the pc; and `disas` at a stop
//! showing the instructions before the pc.

mod common;

use common::*;
use ldb_session::json::Json;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

/// One function's instructions as objdump prints them: (address, text).
type Listing = BTreeMap<String, Vec<(u64, String)>>;

fn objdump(path: &Path) -> Option<Listing> {
    let o = Command::new("objdump").args(["-d", "-M", "intel", "--no-show-raw-insn"]).arg(path).output().ok()?;
    if !o.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let mut out = Listing::new();
    let mut cur: Option<String> = None;
    for l in text.lines() {
        // `0000000000401216 <add>:`
        if let Some(name) = l.strip_suffix(">:").and_then(|x| x.split_once(" <")).map(|x| x.1) {
            cur = Some(name.to_string());
            continue;
        }
        let Some(f) = &cur else { continue };
        let Some((a, t)) = l.trim_start().split_once(":\t") else { continue };
        let Ok(a) = u64::from_str_radix(a, 16) else { continue };
        out.entry(f.clone()).or_default().push((a, t.to_string()));
    }
    Some(out)
}

/// An instruction text without symbol annotations, `0x` prefixes and padding, and the
/// symbol it names (`<add>`, `<counter>`), if any.
fn norm(t: &str) -> (String, Option<String>) {
    let mut s = String::new();
    let mut sym = None;
    let mut rest = t;
    while let Some(i) = rest.find('<') {
        s.push_str(&rest[..i]);
        match rest[i..].find('>') {
            Some(j) => {
                sym = Some(rest[i + 1..i + j].to_string());
                rest = &rest[i + j + 1..];
            }
            None => {
                rest = &rest[i..];
                break;
            }
        }
    }
    s.push_str(rest);
    let s = s.replace("0x", "");
    (s.split_whitespace().collect::<Vec<_>>().join(" "), sym)
}

const FUNCS: &[&str] = &["add", "target_fn", "walk", "use_inline", "recurse", "worker", "cmp_crash", "main"];

#[test]
fn disas_text_matches_objdump() {
    let inf = need_inferiors!();
    let progs = inf.progs.clone();
    with_timeout(300, move || {
        for p in &progs {
            let Some(listing) = objdump(&p.path) else { return };
            let l = Ldb::new("disas-objdump");
            l.ok(&["open", p.path.to_str().unwrap()]);
            let mut checked = 0;
            for f in FUNCS {
                // objdump names local symbols too (`cmp_crash`); -O2 may have renamed or
                // dropped some functions (`.isra`, inlined into all callers).
                let Some(want) = listing.get(*f) else { continue };
                let n = want.len().min(200);
                let (code, j) = l.json(&["disas", f, &n.to_string(), "--budget", "100000"]);
                assert_eq!(code, 0, "{}: disas {f}: {j}", p.label);
                let got = j.get("instructions").and_then(Json::as_arr).unwrap();
                assert_eq!(got.len(), n, "{}: {f}", p.label);
                for ((addr, text), g) in want.iter().zip(got) {
                    let ga = u64::from_str_radix(g.get("addr").unwrap().as_str().unwrap().trim_start_matches("0x"), 16).unwrap();
                    assert_eq!(ga, *addr, "{}: {f}: addresses diverge", p.label);
                    let gt = g.get("text").and_then(|t| t.as_str()).unwrap_or_else(|| panic!("{}: {f} {addr:#x}: no text: {g}", p.label));
                    let (ours, our_sym) = norm(gt);
                    let (theirs, their_sym) = norm(text);
                    assert_eq!(ours, theirs, "{}: {f} at {addr:#x}: ours {gt:?}, objdump {text:?}", p.label);
                    // Branch targets and RIP-relative addresses are named alike (calls
                    // through the PLT are not symbolized by ldb).
                    if let (Some(o), Some(t)) = (&our_sym, &their_sym) {
                        if !t.contains("@plt") && !t.starts_with('.') {
                            assert_eq!(o, t, "{}: {f} at {addr:#x}: ours {gt:?}, objdump {text:?}", p.label);
                        }
                    }
                    assert!(!gt.contains("  "), "single spaces: {gt:?}");
                    checked += 1;
                }
            }
            assert!(checked > 50, "{}: only {checked} instructions compared", p.label);
            eprintln!("{}: {checked} instructions equal to objdump's", p.label);
            // The text output: mnemonics, the function named once, `<+off>` after.
            let t = l.ok(&["disas", "add", "3"]);
            let lines: Vec<&str> = t.text.lines().collect();
            assert!(lines[0].ends_with("instructions (Intel syntax)"), "{}", t.text);
            assert!(lines[1].contains(" <add> ") && lines[2].contains(" <+0x"), "{}", t.text);
        }
    });
}

#[test]
fn crash_report_names_the_faulting_instruction() {
    let inf = need_inferiors!();
    let progs: Vec<Prog> = inf.progs.iter().filter(|p| !p.pie).cloned().collect();
    with_timeout(300, move || {
        for p in &progs {
            let Some(listing) = objdump(&p.path) else { return };
            for (mode, func) in [(&["segv"][..], "walk"), (&["qsort"][..], "cmp_crash")] {
                let l = Ldb::new("disas-crash");
                let mut open = vec!["open", p.path.to_str().unwrap(), "--"];
                open.extend_from_slice(mode);
                l.ok(&open);
                let (_, j) = l.json(&["run"]);
                let head = j.get("head").unwrap();
                let pc = u64::from_str_radix(head.get("pc").unwrap().as_str().unwrap().trim_start_matches("0x"), 16).unwrap();
                let insn = head.get("insn").and_then(|i| i.as_str()).unwrap_or_else(|| panic!("{}: no insn: {j}", p.label));
                let text = l.ok(&["wait"]);
                assert!(text.has(&format!("\ninsn: {insn}\n")), "{}", text.text);
                // objdump's instruction at the pc (in the crashing function, or a clone).
                let theirs = listing
                    .iter()
                    .filter(|(name, _)| name.starts_with(func))
                    .flat_map(|(_, v)| v.iter())
                    .find(|(a, _)| *a == pc)
                    .map(|(_, t)| t.clone())
                    .unwrap_or_else(|| panic!("{}: objdump has nothing at {pc:#x}", p.label));
                assert_eq!(norm(insn).0, norm(&theirs).0, "{}: {mode:?}", p.label);
                // The fault operand is that instruction's memory operand.
                let operand = head.get("fault").unwrap().get("operand").unwrap().as_str().unwrap();
                assert!(insn.contains(operand), "{insn} / {operand}");
                // `disas` at the stop: instructions before the pc, then the pc marked.
                let d = l.ok(&["disas", "--budget", "4000"]);
                let marked: Vec<&str> = d.text.lines().filter(|x| x.starts_with("=> ")).collect();
                assert_eq!(marked.len(), 1, "{}", d.text);
                assert!(marked[0].ends_with(insn), "{}", d.text);
                let pos = d.text.lines().position(|x| x.starts_with("=> ")).unwrap();
                assert!((2..=5).contains(&pos), "the pc after a few earlier instructions: {}", d.text);
            }
        }
    });
}
