//! Decoder oracle: compiles C and C++ programs with gcc and clang (-O0 and
//! -O2, DWARF 4 and 5), takes every exprloc attribute and every
//! location-list expression from the result, decodes it with `op_at`, and
//! compares the operation sequence (names and numeric operands, nested
//! `entry_value` blocks included) with what `llvm-dwarfdump -v` prints for
//! the same expression.
//!
//! Register names and type names in llvm-dwarfdump's text are not compared
//! (they come from LLVM's tables, not the expression); the numbers are.
//! Where llvm-dwarfdump itself fails (`<decoding error>`), the ops before it
//! must agree and our decoder must succeed on the rest; such expressions are
//! counted separately.
//!
//! Skips (with a message) if llvm-dwarfdump or a compiler is missing. More
//! sources can be added with `LDB_EXPR_EXTRA_SRC=/path/a.c:/path/b.cc`
//! (each compiled with every configuration).

#![allow(non_upper_case_globals)]

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use common::dwarf::{load, Sects};
use ldb_expr::{op_at, Encoding, Op};

/// Opcode names from `src/consts.rs`.
fn op_names() -> HashMap<u8, String> {
    let text = include_str!("../src/consts.rs");
    let mut m = HashMap::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("pub const DW_OP_") else {
            continue;
        };
        let Some((name, rest)) = rest.split_once(": u8 = 0x") else {
            continue;
        };
        if name == "lo_user" || name == "hi_user" {
            continue;
        }
        let v = u8::from_str_radix(rest.trim_end_matches(';'), 16).unwrap();
        m.entry(v).or_insert_with(|| format!("DW_OP_{name}"));
    }
    m
}

/// An operation as compared: name, numeric operands, nested block.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SOp {
    name: String,
    nums: Vec<i128>,
    nested: Option<Vec<SOp>>,
}

fn sop(name: &str, nums: Vec<i128>) -> SOp {
    SOp {
        name: name.to_string(),
        nums,
        nested: None,
    }
}

/// Our decoding of `expr`, in llvm-dwarfdump's operand conventions.
/// Returns the ops and whether decoding failed (an `<error>` op is last).
fn ours(names: &HashMap<u8, String>, expr: &[u8], enc: Encoding, stats: &mut Stats) -> Vec<SOp> {
    let mut v = Vec::new();
    let mut off = 0;
    while off < expr.len() {
        let code = expr[off];
        let (op, next) = match op_at(expr, off, enc) {
            Ok(x) => x,
            Err(e) => {
                v.push(sop(&format!("<error {e:?}>"), vec![]));
                return v;
            }
        };
        assert!(next > off, "op_at did not advance");
        *stats.per_op.entry(code).or_default() += 1;
        let name = names[&code].clone();
        let n = |x: u64| x as i128;
        let s = |x: i64| x as i128;
        let signed_const = matches!(code, 0x09 | 0x0b | 0x0d | 0x0f | 0x11);
        let mut o = match op {
            Op::Addr(a) => sop(&name, vec![n(a)]),
            Op::Const(_) if (0x30..=0x4f).contains(&code) => sop(&name, vec![]),
            Op::Const(c) if signed_const => sop(&name, vec![s(c as i64)]),
            Op::Const(c) => sop(&name, vec![n(c)]),
            Op::DerefSize(k) | Op::XDerefSize(k) | Op::Pick(k) => sop(&name, vec![k as i128]),
            Op::PlusUconst(c) | Op::Piece(c) | Op::Addrx(c) | Op::Constx(c) => {
                sop(&name, vec![n(c)])
            }
            Op::Bra(k) | Op::Skip(k) => sop(&name, vec![k as i128]),
            Op::Reg(_) => sop(&name, vec![]),
            Op::Breg(_, k) => sop(&name, vec![s(k)]),
            Op::Fbreg(k) => sop(&name, vec![s(k)]),
            Op::BitPiece(a, b) => sop(&name, vec![n(a), n(b)]),
            Op::CallUnit(d) | Op::CallRef(d) | Op::ParameterRef(d) | Op::VariableValue(d) => {
                sop(&name, vec![n(d)])
            }
            Op::ImplicitValue(o, l) => {
                let mut nums = vec![l as i128];
                nums.extend(expr[o..o + l].iter().map(|&b| b as i128));
                sop(&name, nums)
            }
            Op::ImplicitPointer(d, k) => sop(&name, vec![n(d), s(k)]),
            Op::EntryValue(o, l) => {
                let mut e = sop(&name, vec![]);
                e.nested = Some(ours(names, &expr[o..o + l], enc, stats));
                e
            }
            Op::ConstType(d, o, l) => {
                let mut nums = vec![n(d), l as i128];
                nums.extend(expr[o..o + l as usize].iter().map(|&b| b as i128));
                sop(&name, nums)
            }
            Op::RegvalType(_, d) => sop(&name, vec![n(d)]),
            Op::DerefType(k, d) | Op::XDerefType(k, d) => sop(&name, vec![k as i128, n(d)]),
            Op::Convert(d) | Op::Reinterpret(d) => sop(&name, vec![n(d)]),
            Op::EncodedAddr(_, a) => sop(&name, vec![n(a)]),
            Op::WasmLocation(k, i) => sop(&name, vec![k as i128, n(i)]),
            Op::LlvmUser(k) => sop(&name, vec![n(k)]),
            _ => sop(&name, vec![]),
        };
        if o.name.is_empty() {
            o.name = format!("{code:#x}");
        }
        v.push(o);
        off = next;
    }
    v
}

/// Splits at ", " outside parentheses and quotes.
fn split_top(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quoted = false;
    let mut cur = String::new();
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == '"' {
            quoted = !quoted;
        } else if !quoted && c == '(' {
            depth += 1;
        } else if !quoted && c == ')' {
            depth -= 1;
        } else if !quoted && depth == 0 && c == ',' && i + 1 < b.len() && b[i + 1] == ' ' {
            out.push(std::mem::take(&mut cur));
            i += 2;
            continue;
        }
        cur.push(c);
        i += 1;
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

fn parse_num(t: &str) -> Option<i128> {
    if let Some(h) = t.strip_prefix("0x") {
        return i128::from_str_radix(h, 16).ok();
    }
    if let Some(d) = t.strip_prefix('+') {
        return d.parse().ok();
    }
    if t.starts_with('-') {
        return t.parse().ok();
    }
    t.parse().ok()
}

/// llvm-dwarfdump's text for one expression, parsed.
fn theirs(text: &str) -> Vec<SOp> {
    let mut v = Vec::new();
    for tok in split_top(text.trim()) {
        let tok = tok.trim();
        if tok.starts_with("<decoding error>") {
            v.push(sop("<decoding error>", vec![]));
            return v;
        }
        let end = tok.find([' ', '(']).unwrap_or(tok.len());
        let name = &tok[..end];
        let mut rest = &tok[end..];
        let mut nested = None;
        if rest.starts_with('(') {
            match rest.rfind(')') {
                Some(close) => {
                    nested = Some(theirs(&rest[1..close]));
                    rest = &rest[close + 1..];
                }
                None => {
                    // llvm-dwarfdump gave up inside the block.
                    let inner = theirs(&rest[1..]);
                    assert!(
                        inner.iter().any(|o| o.name == "<decoding error>"),
                        "unbalanced {text:?}"
                    );
                    v.push(SOp {
                        name: name.to_string(),
                        nums: vec![],
                        nested: Some(inner),
                    });
                    return v;
                }
            }
        }
        // Drop quoted strings; keep the first number of "(0xA -> 0xB)".
        let mut cleaned = String::new();
        let mut q = false;
        for c in rest.chars() {
            if c == '"' {
                q = !q;
            } else if !q {
                cleaned.push(c);
            }
        }
        let mut nums = Vec::new();
        let mut words = cleaned.split_whitespace().peekable();
        while let Some(w) = words.next() {
            if let Some(inner) = w.strip_prefix('(') {
                nums.push(parse_num(inner).unwrap_or_else(|| panic!("operand {w:?} in {text:?}")));
                for x in words.by_ref() {
                    if x.ends_with(')') {
                        break;
                    }
                }
                continue;
            }
            if w.starts_with("0x")
                || w.starts_with('+')
                || w.starts_with('-')
                || w.chars().all(|c| c.is_ascii_digit())
            {
                nums.push(parse_num(w).unwrap_or_else(|| panic!("operand {w:?} in {text:?}")));
                continue;
            }
            // A register name, possibly with an offset: "RBX+8", "R14-16".
            if let Some(p) = w.find(['+', '-']) {
                nums.push(
                    parse_num(&w[p..]).unwrap_or_else(|| panic!("operand {w:?} in {text:?}")),
                );
            }
        }
        v.push(SOp {
            name: name.to_string(),
            nums,
            nested,
        });
    }
    v
}

/// GNU and standard spellings of the same operation, as llvm-dwarfdump may
/// print either.
fn canonical(name: &str) -> &str {
    match name {
        "DW_OP_GNU_entry_value" => "DW_OP_entry_value",
        "DW_OP_GNU_implicit_pointer" => "DW_OP_implicit_pointer",
        "DW_OP_GNU_const_type" => "DW_OP_const_type",
        "DW_OP_GNU_regval_type" => "DW_OP_regval_type",
        "DW_OP_GNU_deref_type" => "DW_OP_deref_type",
        "DW_OP_GNU_convert" => "DW_OP_convert",
        "DW_OP_GNU_reinterpret" => "DW_OP_reinterpret",
        "DW_OP_GNU_addr_index" => "DW_OP_addrx",
        "DW_OP_GNU_const_index" => "DW_OP_constx",
        "DW_OP_GNU_push_tls_address" => "DW_OP_form_tls_address",
        "DW_OP_APPLE_uninit" => "DW_OP_GNU_uninit",
        n => n,
    }
}

/// Compares our ops with llvm-dwarfdump's. Returns Err(reason) on a
/// mismatch, Ok(true) if llvm-dwarfdump gave up part way (and we agreed up
/// to there).
fn agree(mine: &[SOp], llvm: &[SOp]) -> Result<bool, String> {
    for (i, t) in llvm.iter().enumerate() {
        if t.name == "<decoding error>" {
            if mine.iter().any(|m| m.name.starts_with("<error")) {
                return Err("both failed".into());
            }
            return Ok(true);
        }
        let Some(m) = mine.get(i) else {
            return Err(format!("op {i}: we have no op, llvm has {t:?}"));
        };
        if canonical(&m.name) != canonical(&t.name) {
            return Err(format!("op {i}: name {} vs {}", m.name, t.name));
        }
        if m.nums != t.nums {
            return Err(format!(
                "op {i} {}: operands {:?} vs {:?}",
                m.name, m.nums, t.nums
            ));
        }
        match (&m.nested, &t.nested) {
            (Some(a), Some(b)) => {
                if agree(a, b)? {
                    return Ok(true);
                }
            }
            (None, None) => {}
            _ => return Err(format!("op {i}: nested block differs")),
        }
    }
    if mine.len() != llvm.len() {
        return Err(format!("{} ops vs {}", mine.len(), llvm.len()));
    }
    Ok(false)
}

#[derive(Default, Debug)]
struct Stats {
    exprlocs: usize,
    list_exprs: usize,
    ops: usize,
    llvm_gave_up: usize,
    per_op: HashMap<u8, usize>,
    max_len: usize,
}

/// llvm-dwarfdump's expressions per entry: (attribute name, exprloc text or
/// list entry texts).
type LlvmAttrs = HashMap<u64, Vec<(String, Vec<String>, bool)>>;

fn parse_llvm(text: &str) -> LlvmAttrs {
    let mut out: LlvmAttrs = HashMap::new();
    let mut cur_die: Option<u64> = None;
    let mut in_list = false;
    for line in text.lines() {
        if line.starts_with("0x") && line.len() > 11 && &line[10..11] == ":" {
            cur_die = Some(u64::from_str_radix(&line[2..10], 16).unwrap());
            in_list = false;
            continue;
        }
        let t = line.trim();
        let Some(d) = cur_die else { continue };
        if t.starts_with("DW_AT_") {
            in_list = false;
            let Some((name, rest)) = t.split_once(' ') else {
                continue;
            };
            let rest = rest.trim_start();
            let Some((form, val)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) else {
                continue;
            };
            let val = val.trim_start();
            let val = val.strip_prefix('(').unwrap_or(val);
            if form == "DW_FORM_exprloc" {
                let v = val.strip_suffix(')').unwrap_or(val);
                out.entry(d)
                    .or_default()
                    .push((name.to_string(), vec![v.to_string()], false));
            } else if (form == "DW_FORM_sec_offset" || form == "DW_FORM_loclistx")
                && val.trim_end().ends_with(':')
            {
                out.entry(d)
                    .or_default()
                    .push((name.to_string(), vec![], true));
                in_list = true;
            }
            continue;
        }
        if in_list {
            let entries = &mut out.get_mut(&d).unwrap().last_mut().unwrap().1;
            if let Some(p) = t.find("): ") {
                entries.push(t[p + 3..].to_string());
            } else if let Some(r) = t.strip_prefix("<default>: ") {
                entries.push(r.to_string());
            } else if t.ends_with("):") || t.ends_with("): )") {
                entries.push(String::new());
            } else {
                entries.push(format!("<unparsed {t}>"));
            }
        }
    }
    out
}

fn check_file(path: &Path, names: &HashMap<u8, String>) -> Result<Stats, Vec<String>> {
    let out = Command::new("llvm-dwarfdump")
        .arg("-v")
        .arg("--debug-info")
        .arg(path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "llvm-dwarfdump failed on {}",
        path.display()
    );
    let llvm = parse_llvm(&String::from_utf8_lossy(&out.stdout));
    let s = Sects::load(path);
    let dw = load(&s);
    let mut st = Stats::default();
    let mut errs = Vec::new();
    for d in &dw.dies {
        let enc = dw.units[d.unit].enc;
        let theirs_attrs = llvm.get(&(d.offset as u64));
        let mut k = 0;
        for a in &d.attrs {
            let is_expr = matches!(a.value, ldb_dwarf::AttrValue::Exprloc(_, _));
            let is_list = a.list.is_some();
            if !is_expr && !is_list {
                continue;
            }
            let at = format!("{}: DIE {:#x} attr {:#x}", path.display(), d.offset, a.name);
            let Some(t) = theirs_attrs.and_then(|v| v.get(k)) else {
                errs.push(format!("{at}: llvm-dwarfdump shows no expression"));
                k += 1;
                continue;
            };
            k += 1;
            let exprs: Vec<&[u8]> = if is_expr {
                vec![a.expr.as_deref().unwrap()]
            } else {
                a.list
                    .as_ref()
                    .unwrap()
                    .iter()
                    .map(|e| e.expr.as_slice())
                    .collect()
            };
            if exprs.len() != t.1.len() {
                errs.push(format!(
                    "{at}: {} expressions vs {} ({:?})",
                    exprs.len(),
                    t.1.len(),
                    t.1
                ));
                continue;
            }
            for (j, (e, text)) in exprs.iter().zip(&t.1).enumerate() {
                // The closing parenthesis of a list is on its last entry.
                let text = if is_list && j + 1 == exprs.len() {
                    text.strip_suffix(')').unwrap_or(text)
                } else {
                    text.as_str()
                };
                if is_expr {
                    st.exprlocs += 1;
                } else {
                    st.list_exprs += 1;
                }
                st.max_len = st.max_len.max(e.len());
                let mine = ours(names, e, enc, &mut st);
                st.ops += mine.len();
                let th = theirs(text);
                match agree(&mine, &th) {
                    Ok(gave_up) => {
                        if gave_up {
                            st.llvm_gave_up += 1;
                        }
                    }
                    Err(why) => errs.push(format!(
                        "{at} expr {j} {e:02x?}: {why}\n  ours  {mine:?}\n  llvm  {text}"
                    )),
                }
            }
        }
    }
    if errs.is_empty() {
        Ok(st)
    } else {
        Err(errs)
    }
}

fn have(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn decoder_against_llvm_dwarfdump() {
    if !have("llvm-dwarfdump") {
        eprintln!("llvm-dwarfdump missing; skipping");
        return;
    }
    let names = op_names();
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-expr-oracle");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut sources: Vec<(PathBuf, bool)> =
        vec![(data.join("exprs.c"), false), (data.join("exprs.cc"), true)];
    if let Ok(extra) = std::env::var("LDB_EXPR_EXTRA_SRC") {
        for p in extra.split(':').filter(|s| !s.is_empty()) {
            sources.push((PathBuf::from(p), p.ends_with(".cc") || p.ends_with(".cpp")));
        }
    }
    let mut jobs = Vec::new();
    for (si, (src, cxx)) in sources.iter().enumerate() {
        let compilers: [&str; 2] = if *cxx {
            ["g++", "clang++"]
        } else {
            ["gcc", "clang"]
        };
        for c in compilers {
            for opt in ["-O0", "-O2"] {
                for dw in ["-gdwarf-4", "-gdwarf-5"] {
                    jobs.push((si, src.clone(), c, opt, dw));
                }
            }
        }
    }
    let failures = Mutex::new(Vec::<String>::new());
    let totals = Mutex::new(Stats::default());
    let skipped = Mutex::new(Vec::<String>::new());
    let files = Mutex::new(0usize);
    std::thread::scope(|scope| {
        for (si, src, c, opt, dw) in &jobs {
            let (names, root, failures, totals, skipped, files) =
                (&names, &root, &failures, &totals, &skipped, &files);
            scope.spawn(move || {
                if !have(c) {
                    skipped.lock().unwrap().push(c.to_string());
                    return;
                }
                let exe = root.join(format!("{si}-{c}{opt}{dw}"));
                let st = Command::new(c)
                    .args([*opt, *dw, "-g", "-gz=none", "-w"])
                    .arg(src)
                    .arg("-o")
                    .arg(&exe)
                    .output()
                    .unwrap();
                if !st.status.success() {
                    failures.lock().unwrap().push(format!(
                        "{c} {opt} {dw} {}: {}",
                        src.display(),
                        String::from_utf8_lossy(&st.stderr)
                    ));
                    return;
                }
                match check_file(&exe, names) {
                    Ok(s) => {
                        let mut t = totals.lock().unwrap();
                        t.exprlocs += s.exprlocs;
                        t.list_exprs += s.list_exprs;
                        t.ops += s.ops;
                        t.llvm_gave_up += s.llvm_gave_up;
                        t.max_len = t.max_len.max(s.max_len);
                        for (k, v) in s.per_op {
                            *t.per_op.entry(k).or_default() += v;
                        }
                        *files.lock().unwrap() += 1;
                    }
                    Err(e) => {
                        let mut f = failures.lock().unwrap();
                        f.push(format!(
                            "{c} {opt} {dw} {}: {} mismatches",
                            src.display(),
                            e.len()
                        ));
                        f.extend(e.into_iter().take(20));
                    }
                }
            });
        }
    });
    let t = totals.into_inner().unwrap();
    let sk = skipped.into_inner().unwrap();
    if !sk.is_empty() {
        eprintln!("skipped, compiler missing: {sk:?}");
    }
    let mut kinds: Vec<_> = t.per_op.iter().map(|(k, v)| (*k, *v)).collect();
    kinds.sort();
    eprintln!(
        "decoder oracle: {} files, {} exprlocs + {} location-list expressions = {} expressions, {} ops, {} distinct opcodes, longest {} bytes; llvm-dwarfdump gave up on {}",
        files.into_inner().unwrap(),
        t.exprlocs,
        t.list_exprs,
        t.exprlocs + t.list_exprs,
        t.ops,
        kinds.len(),
        t.max_len,
        t.llvm_gave_up
    );
    eprintln!(
        "opcodes seen: {}",
        kinds
            .iter()
            .map(|(k, v)| format!("{}={v}", names[k]))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let f = failures.into_inner().unwrap();
    assert!(f.is_empty(), "mismatches:\n{}", f.join("\n"));
    assert!(t.exprlocs + t.list_exprs > 0 || !sk.is_empty());
}
