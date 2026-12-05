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
            let mut plt_calls = 0;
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
                    // Branch targets and RIP-relative addresses are named alike, calls
                    // through the PLT included (`<printf@plt>`), before the program runs
                    // (link-time addresses) as after.
                    if let Some(t) = their_sym.as_ref().filter(|t| !t.starts_with('.')) {
                        // ldb names symbols without their version (`stdout`, objdump's
                        // `stdout@GLIBC_2.2.5`), and a GOT slot `stdout@got`.
                        let got = our_sym.as_ref().is_some_and(|o| o.ends_with("@got"));
                        let t = &match t.split_once('@') {
                            Some((n, _)) if got => format!("{n}@got"),
                            Some((n, v)) if v != "plt" => n.to_string(),
                            _ => t.clone(),
                        };
                        // An address no symbol covers is `module+0x...` for ldb, objdump
                        // names it after the symbol before it (`_IO_stdin_used+0x4`).
                        let fallback = our_sym.as_ref().is_some_and(|o| o.starts_with(&format!("{}+0x", p.label)));
                        // A part of a function GCC split off (`main.cold`) or cloned
                        // (`.isra.0`, `.part.0`) has the function's DWARF name in ldb.
                        let (t_base, t_off) = t.split_once('+').map_or((t.as_str(), ""), |(a, b)| (a, b));
                        let clone = our_sym.as_ref().is_some_and(|o| {
                            let (o_base, o_off) = o.split_once('+').map_or((o.as_str(), ""), |(a, b)| (a, b));
                            t_base.starts_with(&format!("{o_base}.")) && (o_off == t_off || t_off.is_empty())
                        });
                        if t.ends_with("@plt") || !fallback && !clone {
                            assert_eq!(our_sym.as_ref(), Some(t), "{}: {f} at {addr:#x}: ours {gt:?}, objdump {text:?}", p.label);
                        }
                        plt_calls += t.ends_with("@plt") as usize;
                    }
                    assert!(!gt.contains("  "), "single spaces: {gt:?}");
                    checked += 1;
                }
            }
            assert!(checked > 50, "{}: only {checked} instructions compared", p.label);
            assert!(plt_calls > 0, "{}: no call through the PLT compared", p.label);
            eprintln!("{}: {checked} instructions equal to objdump's ({plt_calls} calls through the PLT)", p.label);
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

/// PLT entries are named as objdump names them (`printf@plt`; objdump as a test oracle
/// only, decision D3), in every layout the linkers make: GCC and ld with lazy binding
/// (`.plt`), with `-z now`, with IBT (`.plt.sec`, the call targets, after a lazy
/// `.plt`), and clang with lld (its own `.plt` and `.plt.sec`). `info`, `disas` and the
/// call targets agree before the program runs; at a stop in a stub, `bt` names it.
#[test]
fn plt_entries_are_named_as_objdump_names_them() {
    with_timeout(300, move || {
        let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-plt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("plt.c");
        std::fs::write(
            &src,
            "#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n\
             int main(int argc, char **argv) {\n  char *p = malloc(64);\n  strcpy(p, argc > 1 ? argv[1] : \"plt\");\n  printf(\"%s %zu\\n\", p, strlen(p));\n  puts(\"done\");\n  free(p);\n  return argc > 5;\n}\n",
        )
        .unwrap();
        let variants: &[(&str, &[&str])] = &[
            ("gcc", &["-Wl,-z,lazy"]),
            ("gcc", &["-no-pie", "-fno-pie", "-Wl,-z,now"]),
            ("gcc", &["-fcf-protection=full", "-Wl,-z,ibtplt", "-Wl,-z,lazy"]),
            ("gcc", &["-no-pie", "-fno-pie", "-fcf-protection=full", "-Wl,-z,ibtplt", "-Wl,-z,now"]),
            ("clang", &["-fuse-ld=lld", "-Wl,-z,lazy"]),
            ("clang", &["-fuse-ld=lld", "-fcf-protection=full", "-Wl,-z,ibtplt"]),
        ];
        let mut built = 0;
        for (k, (cc, flags)) in variants.iter().enumerate() {
            let exe = dir.join(format!("plt-{k}-{cc}"));
            let ok = Command::new(cc).args(["-g", "-O0"]).args(*flags).arg("-o").arg(&exe).arg(&src).output().is_ok_and(|o| o.status.success());
            if !ok {
                eprintln!("skipped: {cc} {flags:?} could not build");
                continue;
            }
            let Some(o) = Command::new("objdump").args(["-d", "-w"]).arg(&exe).output().ok().filter(|o| o.status.success()) else { return };
            let text = String::from_utf8_lossy(&o.stdout).into_owned();
            // Entry headers in the PLT sections, and the call targets.
            let mut entries: BTreeMap<u64, String> = BTreeMap::new();
            let mut section = String::new();
            let mut sections = Vec::new();
            for l in text.lines() {
                if let Some(s) = l.strip_prefix("Disassembly of section ").and_then(|s| s.strip_suffix(':')) {
                    section = s.to_string();
                    continue;
                }
                if let Some((a, n)) = l.strip_suffix(">:").and_then(|x| x.split_once(" <")) {
                    if section.starts_with(".plt") && n.ends_with("@plt") {
                        entries.insert(u64::from_str_radix(a, 16).unwrap(), n.to_string());
                        if !sections.contains(&section) {
                            sections.push(section.clone());
                        }
                    }
                }
                if let Some(i) = l.find("call   ") {
                    if let Some((a, n)) = l[i + 7..].trim().strip_suffix('>').and_then(|x| x.split_once(" <")) {
                        if n.ends_with("@plt") {
                            entries.insert(u64::from_str_radix(a, 16).unwrap(), n.to_string());
                        }
                    }
                }
            }
            for f in ["malloc@plt", "printf@plt", "puts@plt", "free@plt"] {
                assert!(entries.values().any(|n| n == f), "{cc} {flags:?}: objdump names no {f}: {entries:?}");
            }
            let l = Ldb::new("disas-plt");
            l.ok(&["open", exe.to_str().unwrap()]);
            for (a, n) in &entries {
                let t = l.ok(&["info", &format!("{a:#x}")]);
                assert!(t.text.starts_with(&format!("{a:#x}: {n} (")), "{cc} {flags:?} {sections:?}: {a:#x} is {n}: {}", t.text);
            }
            let d = l.ok(&["disas", "main", "60", "--budget", "8000"]);
            for n in ["malloc@plt", "printf@plt", "puts@plt", "free@plt"] {
                assert!(d.text.lines().any(|x| x.contains(" call 0x") && x.ends_with(&format!(" <{n}>"))), "{cc} {flags:?}: no call of {n}:\n{}", d.text);
            }
            // At a breakpoint on the stub, the backtrace names it.
            l.ok(&["break", "puts@plt"]);
            let r = l.ok(&["run"]);
            assert!(r.has(" puts@plt (") && r.text.lines().any(|x| x.starts_with("f0 ") && x.contains(" puts@plt (")), "{cc} {flags:?}:\n{}", r.text);
            assert!(r.text.lines().any(|x| x.starts_with("f1 ") && x.contains(" main(")), "{cc} {flags:?}: main calls it:\n{}", r.text);
            l.ok(&["close"]);
            eprintln!("{cc} {flags:?}: {} PLT names equal to objdump's in {sections:?}", entries.len());
            built += 1;
        }
        assert!(built >= 4 || !Command::new("gcc").arg("--version").output().is_ok_and(|o| o.status.success()), "too few layouts built");
    });
}

/// objdump's instructions with a RIP-relative operand in a GOT section, by function:
/// (function, address, text, slot, objdump's name of the slot).
fn got_refs(exe: &Path) -> Option<Vec<(String, u64, String, u64, String)>> {
    let o = Command::new("objdump").args(["-h", "-w"]).arg(exe).output().ok().filter(|o| o.status.success())?;
    // ` 19 .got  00000048  0000000000402fa0 ...`: name, size, address.
    let got: Vec<(u64, u64)> = String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let (name, size, vma) = (w.get(1)?, w.get(2)?, w.get(3)?);
            (*name == ".got" || name.starts_with(".got.")).then_some(())?;
            let lo = u64::from_str_radix(vma, 16).ok()?;
            Some((lo, lo + u64::from_str_radix(size, 16).ok()?))
        })
        .collect();
    let listing = objdump(exe)?;
    let mut out = Vec::new();
    for (f, insns) in &listing {
        for (a, t) in insns {
            // `call   QWORD PTR [rip+0x1ea8]        # 402fd8 <malloc@GLIBC_2.2.5>`
            let Some((_, c)) = t.split_once("# ").filter(|_| t.contains("[rip+")) else { continue };
            let Some((slot, name)) = c.trim().strip_suffix('>').and_then(|x| x.split_once(" <")) else { continue };
            let Ok(slot) = u64::from_str_radix(slot, 16) else { continue };
            if got.iter().any(|&(lo, hi)| slot >= lo && slot < hi) {
                out.push((f.clone(), *a, t.clone(), slot, name.to_string()));
            }
        }
    }
    Some(out)
}

/// Calls, jumps and loads through a GOT slot without a PLT stub (`-fno-plt`,
/// `__attribute__((noplt))`, clang's and lld's direct GOT calls) name the slot after its
/// relocation as objdump does, with `@got` for objdump's version (`call QWORD PTR
/// [rip+0x1ea8] # 0x402fd8 <malloc@got>`, objdump `<malloc@GLIBC_2.2.5>`; objdump as a test
/// oracle only, decision D3): every instruction of the program whose RIP-relative operand
/// objdump names after a GOT slot, the PLT stubs' jumps included, for GCC and clang, PIE
/// and not, with ld and lld, before the program runs and after (relocated). In a static
/// build the IFUNC slots (`R_X86_64_IRELATIVE`, objdump's `_GLOBAL_OFFSET_TABLE_+0x18`) are
/// named after the IFUNC symbol at the resolver (readelf's relocation, objdump's symbol
/// table). `info` describes a slot, and a store into a read-only slot (full RELRO) is
/// named so in the crash report's `insn:` line.
#[test]
fn got_slots_are_named_as_objdump_names_them() {
    with_timeout(600, move || {
        let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-got-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("got.c");
        std::fs::write(
            &src,
            "#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n\
             #ifndef __clang__\n__attribute__((noplt))\n#endif\nchar *getenv(const char *);\n\
             __attribute__((noinline)) void drop(void *p) { free(p); }\n\
             int main(int argc, char **argv) {\n  char *p = malloc(64);\n  strcpy(p, argc > 1 ? argv[1] : \"got\");\n  printf(\"%s %zu\\n\", p, strlen(p));\n  puts(\"done\");\n\
             \x20 void (*volatile release)(void *) = free;\n\
             \x20 if (argc > 2)\n    __asm__ volatile(\"movq $0, malloc@GOTPCREL(%%rip)\" ::: \"memory\");\n\
             \x20 release(malloc(8));\n  drop(p);\n  return argc > 5 + (getenv(\"LDB_GOT\") != 0) + (stdout == 0);\n}\n",
        )
        .unwrap();
        let relro = "-Wl,-z,relro,-z,now";
        let variants: &[(&str, &[&str])] = &[
            ("gcc", &["-fno-plt", "-pie", "-fpie", relro]),
            ("gcc", &["-fno-plt", "-no-pie", "-fno-pie", relro]),
            // Only getenv (`noplt`) through the GOT; the PLT stubs jump through it too.
            ("gcc", &["-pie", "-fpie", relro]),
            ("gcc", &["-fno-plt", "-pie", "-fpie", "-fuse-ld=lld", relro]),
            ("clang", &["-fno-plt", "-pie", "-fpie", "-fuse-ld=bfd", relro]),
            ("clang", &["-fno-plt", "-pie", "-fpie", "-fuse-ld=lld", relro]),
            ("clang", &["-fno-plt", "-no-pie", "-fno-pie", "-fuse-ld=lld", relro]),
            ("gcc", &["-fno-plt", "-static"]),
        ];
        let num = |j: &Json| u64::from_str_radix(j.get("addr").unwrap().as_str().unwrap().trim_start_matches("0x"), 16).unwrap();
        let (mut built, mut compared) = (0, 0);
        for (k, (cc, flags)) in variants.iter().enumerate() {
            let exe = dir.join(format!("got-{k}-{cc}"));
            let ok = Command::new(cc).args(["-g", "-O2"]).args(*flags).arg("-o").arg(&exe).arg(&src).output().is_ok_and(|o| o.status.success());
            if !ok {
                eprintln!("skipped: {cc} {flags:?} could not build");
                continue;
            }
            let static_ = flags.contains(&"-static");
            let Some(refs) = got_refs(&exe) else { return };
            // The name each slot must have (without `@got`), from objdump's name; for a
            // static build from the IRELATIVE relocation and the IFUNC symbols.
            let want: BTreeMap<u64, Vec<String>> = if static_ {
                let r = Command::new("readelf").args(["-rW"]).arg(&exe).output().unwrap();
                let t = Command::new("objdump").args(["-t"]).arg(&exe).output().unwrap();
                let syms = String::from_utf8_lossy(&t.stdout).into_owned();
                // `0000000000439c00 g   i   .text	0000000000000086 .hidden strlen`
                let ifunc = |a: u64| -> Vec<String> {
                    syms.lines()
                        .filter(|l| l.get(17..24).is_some_and(|f| f.contains('i')) && l.split_whitespace().next().and_then(|x| u64::from_str_radix(x, 16).ok()) == Some(a))
                        .filter_map(|l| l.split_whitespace().last().map(str::to_string))
                        .collect()
                };
                String::from_utf8_lossy(&r.stdout)
                    .lines()
                    .filter(|l| l.contains("R_X86_64_IRELATIVE"))
                    .filter_map(|l| {
                        let w: Vec<&str> = l.split_whitespace().collect();
                        Some((u64::from_str_radix(w.first()?, 16).ok()?, ifunc(u64::from_str_radix(w.last()?, 16).ok()?)))
                    })
                    .collect()
            } else {
                refs.iter()
                    .filter(|r| !r.4.contains(['+', '-']))
                    .map(|r| (r.3, vec![r.4.split('@').next().unwrap().to_string()]))
                    .collect()
            };
            let checked: Vec<&(String, u64, String, u64, String)> = refs.iter().filter(|r| want.get(&r.3).is_some_and(|w| !w.is_empty())).collect();
            for n in if static_ { &["strlen"][..] } else { &["malloc", "getenv", "free"][..] } {
                assert!(want.values().any(|w| w.iter().any(|x| x == n)), "{cc} {flags:?}: no GOT slot of {n} named: {refs:?}");
            }
            assert!(checked.iter().any(|r| r.0 == "main"), "{cc} {flags:?}: main uses no GOT slot: {refs:?}");
            let l = Ldb::new("disas-got");
            l.ok(&["open", exe.to_str().unwrap()]);
            let main_at = |l: &Ldb| {
                let (_, j) = l.json(&["disas", "main", "1"]);
                num(&j.get("instructions").and_then(Json::as_arr).unwrap()[0])
            };
            let link_main = main_at(&l);
            // Each instruction, before the program runs and at a stop in main (PIE:
            // relocated); text and the slot's name.
            for when in ["before run", "after run"] {
                if when == "after run" {
                    l.ok(&["break", "main"]);
                    l.ok(&["run"]);
                }
                let bias = main_at(&l).wrapping_sub(link_main);
                for (f, a, text, slot, _) in &checked {
                    let (code, j) = l.json(&["disas", &format!("{:#x}", a.wrapping_add(bias)), "1"]);
                    assert_eq!(code, 0, "{j}");
                    let g = &j.get("instructions").and_then(Json::as_arr).unwrap()[0];
                    let gt = g.get("text").and_then(Json::as_str).unwrap();
                    // The instruction; the slot's address after `#` is relocated.
                    let insn = |t: &str| norm(t.split(" #").next().unwrap()).0;
                    assert_eq!(insn(gt), insn(text), "{cc} {flags:?} {when}: {f} at {a:#x}: ours {gt:?}, objdump {text:?}");
                    let ours = norm(gt).1.unwrap_or_default();
                    let names = &want[slot];
                    assert!(ours.strip_suffix("@got").is_some_and(|n| names.iter().any(|w| w == n)), "{cc} {flags:?} {when}: {f} at {a:#x}: ours {gt:?}, objdump {text:?} ({names:?})");
                    assert!(gt.ends_with(&format!("# {:#x} <{ours}>", slot.wrapping_add(bias))), "{gt}");
                }
            }
            // `info` on a slot.
            let (slot, name) = want.iter().find(|(_, w)| !w.is_empty()).map(|(s, w)| (*s, w[0].clone())).unwrap();
            l.ok(&["close"]);
            let l = Ldb::new("disas-got-info");
            l.ok(&["open", exe.to_str().unwrap()]);
            let t = l.ok(&["info", &format!("{slot:#x}")]);
            assert!(t.text.starts_with(&format!("{slot:#x}: ")) && t.text.contains("@got (") && t.has("\nGOT slot "), "{cc} {flags:?}: {name}: {}", t.text);
            l.ok(&["close"]);
            // The store into malloc's read-only slot: the crash report names it.
            if !static_ {
                let l = Ldb::new("disas-got-crash");
                l.ok(&["open", exe.to_str().unwrap(), "--", "a", "b"]);
                let (_, j) = l.json(&["run"]);
                let insn = j.get("head").and_then(|h| h.get("insn")).and_then(Json::as_str).unwrap_or_else(|| panic!("{cc} {flags:?}: no insn: {j}"));
                assert!(insn.starts_with("mov QWORD PTR [rip+") && insn.ends_with(" <malloc@got>"), "{cc} {flags:?}: {insn}");
                l.ok(&["close"]);
            }
            eprintln!("{cc} {flags:?}: {} instructions through {} GOT slots named as objdump names them, before and after run", checked.len(), checked.iter().map(|r| r.3).collect::<std::collections::BTreeSet<_>>().len());
            compared += checked.len();
            built += 1;
        }
        assert!(built >= 4 || !Command::new("gcc").arg("--version").output().is_ok_and(|o| o.status.success()), "too few layouts built");
        eprintln!("{compared} instructions in {built} builds");
        let _ = std::fs::remove_dir_all(&dir);
    });
}
