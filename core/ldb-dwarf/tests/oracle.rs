//! Differential test against `llvm-dwarfdump -v`: compiles small C and C++
//! programs with gcc and clang in many debug-info configurations and
//! compares every unit header, every entry (offset, tag, abbreviation code,
//! children flag) and every attribute (name, form, decoded value where
//! `llvm-dwarfdump` prints it raw) with what this crate decodes, plus range
//! lists and location list entries.
//!
//! Skips (with a message) if `llvm-dwarfdump` or a compiler is missing.
//! Extra files can be checked with `LDB_DWARF_EXTRA=/path/a:/path/b`.

// DWARF constants keep the standard spelling, also in patterns.
#![allow(non_upper_case_globals)]

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use common::{is_loc_attr, is_range_attr, walk_section, ListItem, MyAttr, MyUnit, Names, Sects, Skeleton};
use ldb_dwarf::consts::*;
use ldb_dwarf::AttrValue;

// ---------------------------------------------------------------------------
// llvm-dwarfdump output

#[derive(Debug, Default)]
struct LAttr {
    name: String,
    form: String,
    /// Text after the opening parenthesis of the value, first line.
    text: String,
    /// Following lines (range and location list entries).
    cont: Vec<String>,
}

#[derive(Debug, Default)]
struct LDie {
    offset: u64,
    /// Tag name, or "NULL".
    tag: String,
    code: u64,
    children: bool,
    attrs: Vec<LAttr>,
}

#[derive(Debug, Default)]
struct LUnit {
    offset: u64,
    fields: HashMap<String, String>,
    next: u64,
    dies: Vec<LDie>,
}

fn hex(s: &str) -> Option<u64> {
    let t = s.trim().trim_start_matches("0x");
    let end = t.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(t.len());
    if end == 0 {
        return None;
    }
    u64::from_str_radix(&t[..end], 16).ok()
}

/// Parses `llvm-dwarfdump -v` output into one list of units per section
/// (".debug_info", ".debug_types", with any ".dwo" suffix removed).
fn parse_llvm(text: &str) -> HashMap<String, Vec<LUnit>> {
    let mut out: HashMap<String, Vec<LUnit>> = HashMap::new();
    let mut cur_sec: Option<String> = None;
    for line in text.lines() {
        if let Some(name) = line.strip_suffix(" contents:") {
            let n = name.trim().trim_end_matches(".dwo").to_string();
            out.entry(n.clone()).or_default();
            cur_sec = Some(n);
            continue;
        }
        let Some(sec) = cur_sec.as_ref() else { continue };
        let units = out.get_mut(sec).unwrap();
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if line.starts_with("0x") && line.contains(" Unit: ") {
            let off = hex(&line[..10]).unwrap();
            let after = &line[line.find("Unit: ").unwrap() + 6..];
            let (body, next) = after.split_once(" (next unit at ").unwrap();
            let mut fields = HashMap::new();
            for piece in body.split(", ") {
                if let Some((k, v)) = piece.split_once(" = ") {
                    fields.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
            units.push(LUnit {
                offset: off,
                fields,
                next: hex(next).unwrap(),
                dies: Vec::new(),
            });
            continue;
        }
        let Some(u) = units.last_mut() else { continue };
        if line.starts_with("0x") && line.len() > 12 && &line[10..11] == ":" {
            let off = hex(&line[..10]).unwrap();
            let rest = line[11..].trim_start();
            if rest.starts_with("NULL") {
                u.dies.push(LDie {
                    offset: off,
                    tag: "NULL".into(),
                    ..Default::default()
                });
                continue;
            }
            let (tag, rest) = rest.split_once(' ').unwrap_or((rest, ""));
            let rest = rest.trim_start();
            let code = rest
                .strip_prefix('[')
                .and_then(|r| r.split_once(']'))
                .map(|(c, _)| c.parse::<u64>().unwrap())
                .unwrap_or(0);
            let after = rest.split_once(']').map(|(_, a)| a).unwrap_or("");
            u.dies.push(LDie {
                offset: off,
                tag: tag.to_string(),
                code,
                children: after.trim_start().starts_with('*'),
                attrs: Vec::new(),
            });
            continue;
        }
        let Some(d) = u.dies.last_mut() else { continue };
        if t.starts_with("DW_AT_") {
            let (name, rest) = t.split_once(' ').unwrap();
            let rest = rest.trim_start();
            let (form, rest) = rest
                .strip_prefix('[')
                .and_then(|r| r.split_once(']'))
                .unwrap();
            // `[DW_FORM_indirect] [DW_FORM_x]`: keep the outer form.
            let rest = rest.trim_start();
            let text = rest.strip_prefix('(').unwrap_or(rest).to_string();
            d.attrs.push(LAttr {
                name: name.to_string(),
                form: form.to_string(),
                text,
                cont: Vec::new(),
            });
            continue;
        }
        if let Some(a) = d.attrs.last_mut() {
            a.cont.push(t.to_string());
        }
    }
    out
}

/// `raw_ostream::write_escaped`, as llvm-dwarfdump prints strings.
fn llvm_escape(s: &[u8]) -> String {
    let mut o = String::new();
    for &c in s {
        match c {
            b'\\' => o.push_str("\\\\"),
            b'\t' => o.push_str("\\t"),
            b'\n' => o.push_str("\\n"),
            b'"' => o.push_str("\\\""),
            0x20..=0x7e => o.push(c as char),
            _ => o.push_str(&format!("\\{:03o}", c)),
        }
    }
    o
}

/// The quoted string in `text` after `marker` (up to the last quote).
fn quoted_after(text: &str, marker: &str) -> Option<String> {
    let i = text.find(marker)? + marker.len();
    let rest = &text[i..];
    let j = rest.rfind('"')?;
    Some(rest[..j].to_string())
}

/// Parses `[0xA, 0xB)` (with an optional `: ops` tail).
fn parse_bracket(line: &str) -> Option<(u64, u64)> {
    let l = line.strip_prefix('[')?;
    let (a, rest) = l.split_once(", ")?;
    let (b, _) = rest.split_once(')')?;
    Some((hex(a)?, hex(b)?))
}

/// Parses `DW_LLE_kind (0xA, 0xB): ops`.
fn parse_raw(line: &str) -> Option<(String, Vec<u64>)> {
    if !line.starts_with("DW_LLE_") {
        return None;
    }
    let (kind, rest) = line.split_once(' ')?;
    let rest = rest.trim_start().strip_prefix('(')?;
    let (args, _) = rest.split_once(')')?;
    let vals = if args.trim().is_empty() {
        vec![]
    } else {
        args.split(", ").map(|a| hex(a).unwrap()).collect()
    };
    Some((kind.to_string(), vals))
}

// ---------------------------------------------------------------------------
// Comparison

#[derive(Default)]
struct Stats {
    units: usize,
    dies: usize,
    attrs: usize,
    values: usize,
    ranges: usize,
    locs: usize,
}

struct Cmp<'a> {
    names: &'a Names,
    /// Checking a `.dwo` file: llvm-dwarfdump cannot resolve address
    /// indices (it has no skeleton) and prints ranges as if the base address
    /// were 0, while this walk resolves them through the skeleton.
    dwo: bool,
    file: String,
    errors: Vec<String>,
    stats: Stats,
}

impl Cmp<'_> {
    fn err(&mut self, msg: String) {
        if self.errors.len() < 40 {
            self.errors.push(format!("{}: {}", self.file, msg));
        }
    }

    fn eq<T: PartialEq + std::fmt::Debug>(&mut self, what: &str, mine: T, theirs: T) -> bool {
        if mine != theirs {
            self.err(format!("{what}: mine {mine:?}, llvm-dwarfdump {theirs:?}"));
            false
        } else {
            true
        }
    }

    fn unit(&mut self, sec: &str, mine: &MyUnit, l: &LUnit) {
        let at = format!("{sec} unit 0x{:x}", l.offset);
        self.eq(&format!("{at} offset"), mine.offset as u64, l.offset);
        let h = match mine.header {
            Ok(h) => h,
            Err(e) => {
                self.err(format!("{at}: header error {e:?}"));
                return;
            }
        };
        self.stats.units += 1;
        self.eq(&format!("{at} next"), h.end as u64, l.next);
        let f = &l.fields;
        if let Some(v) = f.get("version") {
            self.eq(&format!("{at} version"), h.version as u64, hex(v).unwrap());
        }
        if let Some(v) = f.get("abbr_offset") {
            self.eq(&format!("{at} abbr_offset"), h.abbrev_offset, hex(v).unwrap());
        }
        if let Some(v) = f.get("addr_size") {
            self.eq(&format!("{at} addr_size"), h.address_size as u64, hex(v).unwrap());
        }
        if let Some(v) = f.get("format") {
            self.eq(&format!("{at} format"), h.offset_size, if v == "DWARF64" { 8 } else { 4 });
        }
        if let Some(v) = f.get("unit_type") {
            let t = self.names.value(v).unwrap_or(u64::MAX);
            self.eq(&format!("{at} unit_type"), h.unit_type as u64, t);
        }
        if let Some(v) = f.get("DWO_id") {
            self.eq(&format!("{at} dwo_id"), Some(h.dwo_id), hex(v));
        }
        if let Some(v) = f.get("type_signature") {
            self.eq(&format!("{at} type_signature"), h.type_signature, hex(v).unwrap());
        }
        if let Some(v) = f.get("type_offset") {
            self.eq(&format!("{at} type_offset"), h.type_offset, hex(v).unwrap());
        }
        if let Some(e) = mine.error {
            self.err(format!("{at}: walk stopped with {e:?}"));
        }
        if !self.eq(&format!("{at} entry count"), mine.dies.len(), l.dies.len()) {
            // Report the first differing entry for context.
            for (i, (m, t)) in mine.dies.iter().zip(&l.dies).enumerate() {
                if m.die.offset as u64 != t.offset {
                    self.err(format!("{at}: entry {i} at 0x{:x}, llvm-dwarfdump 0x{:x}", m.die.offset, t.offset));
                    break;
                }
            }
        }
        for (m, t) in mine.dies.iter().zip(&l.dies) {
            self.die(&at, h, m, t);
        }
    }

    fn die(&mut self, at: &str, h: ldb_dwarf::UnitHeader, m: &common::MyDie, t: &LDie) {
        self.stats.dies += 1;
        let at = format!("{at} entry 0x{:x}", t.offset);
        self.eq(&format!("{at} offset"), m.die.offset as u64, t.offset);
        if t.tag == "NULL" {
            self.eq(&format!("{at} null"), m.die.is_null(), true);
            return;
        }
        let tag = self.names.value(&t.tag);
        if tag.is_none() {
            self.err(format!("{at}: unknown tag name {}", t.tag));
        }
        self.eq(&format!("{at} tag"), Some(m.die.tag), tag);
        self.eq(&format!("{at} code"), m.die.code, t.code);
        self.eq(&format!("{at} children"), m.die.has_children, t.children);
        if !self.eq(&format!("{at} attribute count"), m.attrs.len(), t.attrs.len()) {
            return;
        }
        for (ma, ta) in m.attrs.iter().zip(&t.attrs) {
            self.attr(&at, h, ma, ta);
        }
    }

    fn attr(&mut self, at: &str, h: ldb_dwarf::UnitHeader, m: &MyAttr, t: &LAttr) {
        self.stats.attrs += 1;
        let at = format!("{at} {}", t.name);
        let name = self.names.value(&t.name);
        if name.is_none() {
            self.err(format!("{at}: unknown attribute name"));
        }
        self.eq(&format!("{at} name"), Some(m.attr.name), name);
        let form = self.names.value(&t.form);
        if form.is_none() {
            self.err(format!("{at}: unknown form name {}", t.form));
        }
        self.eq(&format!("{at} form"), Some(m.attr.form), form);
        let text = t.text.as_str();
        let v = m.attr.value;
        // Set by each branch that compares the value itself.
        let mut checked = true;
        match m.attr.form {
            DW_FORM_strx | DW_FORM_strx1 | DW_FORM_strx2 | DW_FORM_strx3 | DW_FORM_strx4
            | DW_FORM_GNU_str_index => {
                let idx = text.strip_prefix("indexed (").and_then(hex);
                self.eq(&format!("{at} index"), Some(v), idx.map(AttrValue::StrIndex));
                self.string(&at, m, quoted_after(text, "string = \""));
            }
            DW_FORM_strp | DW_FORM_line_strp => {
                let off = text.split_once("[0x").and_then(|(_, r)| hex(r));
                let want = if m.attr.form == DW_FORM_strp {
                    off.map(AttrValue::Strp)
                } else {
                    off.map(AttrValue::LineStrp)
                };
                self.eq(&format!("{at} offset"), Some(v), want);
                self.string(&at, m, quoted_after(text, "] = \""));
            }
            DW_FORM_string => self.string(&at, m, quoted_after(text, "\"")),
            DW_FORM_addr => {
                self.eq(&format!("{at} address"), Some(v), hex(text).map(AttrValue::Addr));
            }
            DW_FORM_addrx | DW_FORM_addrx1 | DW_FORM_addrx2 | DW_FORM_addrx3 | DW_FORM_addrx4
            | DW_FORM_GNU_addr_index => {
                let idx = text.strip_prefix("indexed (").and_then(hex);
                self.eq(&format!("{at} index"), Some(v), idx.map(AttrValue::AddrIndex));
                if let Some((_, a)) = text.split_once("address = 0x") {
                    let want = hex(a);
                    let got = match &m.address {
                        Some(Ok(x)) => Some(*x),
                        _ => None,
                    };
                    self.eq(&format!("{at} resolved address"), got, want);
                }
            }
            DW_FORM_data1 | DW_FORM_data2 | DW_FORM_data4 | DW_FORM_data8 | DW_FORM_udata
            | DW_FORM_sdata | DW_FORM_implicit_const | DW_FORM_flag => {
                let body = text.trim_end_matches(')');
                let num: Option<i128> = if let Some(hx) = body.strip_prefix("0x") {
                    if hx.chars().all(|c| c.is_ascii_hexdigit()) {
                        u64::from_str_radix(hx, 16).ok().map(|x| x as i128)
                    } else {
                        None
                    }
                } else {
                    body.parse::<i64>().ok().map(|x| x as i128)
                };
                if let Some(n) = num {
                    let mine: i128 = match v {
                        AttrValue::Udata(x) => x as i128,
                        AttrValue::Sdata(x) => x as i128,
                        AttrValue::Flag(b) => b as i128,
                        _ => i128::MIN,
                    };
                    // llvm-dwarfdump prints some data constants signed.
                    let size_bits = match m.attr.form {
                        DW_FORM_data1 | DW_FORM_flag => 8,
                        DW_FORM_data2 => 16,
                        DW_FORM_data4 => 32,
                        _ => 64,
                    };
                    let mask: i128 = if size_bits == 64 { u64::MAX as i128 } else { (1i128 << size_bits) - 1 };
                    self.eq(&format!("{at} constant"), mine & mask, n & mask);
                } else {
                    // Printed symbolically (DW_LANG_*, file names, ...).
                    checked = false;
                }
            }
            DW_FORM_flag_present => {
                self.eq(&format!("{at} flag"), v, AttrValue::Flag(true));
                self.eq(&format!("{at} text"), text, "true)");
            }
            DW_FORM_ref1 | DW_FORM_ref2 | DW_FORM_ref4 | DW_FORM_ref8 | DW_FORM_ref_udata => {
                let want = text.split_once("{0x").and_then(|(_, r)| hex(r));
                self.eq(&format!("{at} reference"), m.ref_off, want);
            }
            DW_FORM_ref_addr => {
                self.eq(&format!("{at} reference"), m.ref_off, hex(text));
            }
            DW_FORM_ref_sig8 => {
                self.eq(&format!("{at} signature"), Some(v), hex(text).map(AttrValue::Sig8));
            }
            DW_FORM_sec_offset => {
                self.eq(&format!("{at} offset"), Some(v), hex(text).map(AttrValue::SecOffset));
            }
            DW_FORM_block | DW_FORM_block1 | DW_FORM_block2 | DW_FORM_block4 | DW_FORM_data16 => {
                // `<0xN> aa bb cc )`
                if let Some((n, rest)) = text.strip_prefix("<0x").and_then(|r| r.split_once('>')) {
                    let len = hex(n).unwrap() as usize;
                    let bytes: Vec<u8> = rest
                        .split_whitespace()
                        .filter_map(|b| u8::from_str_radix(b.trim_end_matches(')'), 16).ok())
                        .collect();
                    if m.attr.form == DW_FORM_data16 {
                        let mut mine = Vec::new();
                        if let AttrValue::Data16(lo, hi) = v {
                            mine.extend_from_slice(&lo.to_le_bytes());
                            mine.extend_from_slice(&hi.to_le_bytes());
                        }
                        self.eq(&format!("{at} data16"), mine, bytes);
                    } else {
                        self.eq(&format!("{at} block length"), m.block.as_ref().map(|b| b.len()), Some(len));
                        self.eq(&format!("{at} block"), m.block.clone(), Some(bytes));
                    }
                } else {
                    checked = false;
                }
            }
            DW_FORM_exprloc => {
                // Printed as decoded operations; only check the bytes exist.
                self.eq(&format!("{at} expression"), m.block.is_some(), true);
                checked = false;
            }
            DW_FORM_loclistx | DW_FORM_rnglistx => {
                let idx = text.strip_prefix("indexed (").and_then(hex);
                let want = if m.attr.form == DW_FORM_loclistx {
                    idx.map(AttrValue::LoclistIndex)
                } else {
                    idx.map(AttrValue::RnglistIndex)
                };
                self.eq(&format!("{at} index"), Some(v), want);
                let off = text.split_once("list = 0x").and_then(|(_, r)| hex(r));
                let mine = match &m.list_off {
                    Some(Ok(o)) => Some(*o),
                    _ => None,
                };
                self.eq(&format!("{at} list offset"), mine, off);
            }
            _ => checked = false,
        }
        if checked {
            self.stats.values += 1;
        }
        self.lists(&at, h, m, t);
    }

    fn string(&mut self, at: &str, m: &MyAttr, want: Option<String>) {
        let got = match &m.string {
            Some(Ok(s)) => Some(llvm_escape(s)),
            Some(Err(e)) => Some(format!("<error {e:?}>")),
            None => None,
        };
        self.eq(&format!("{at} string"), got, want);
    }

    fn lists(&mut self, at: &str, _h: ldb_dwarf::UnitHeader, m: &MyAttr, t: &LAttr) {
        if t.cont.is_empty() || t.cont.iter().any(|c| c.contains("error") || c.contains("unresolved")) {
            return;
        }
        let resolved: Vec<(u64, u64)> = t.cont.iter().filter_map(|c| parse_bracket(c)).collect();
        let raw: Vec<(String, Vec<u64>)> = t.cont.iter().filter_map(|c| parse_raw(c)).collect();
        let defaults = t.cont.iter().filter(|c| c.starts_with("<default>")).count();
        if is_range_attr(m.attr.name) {
            let mine: Option<Vec<(u64, u64)>> = match &m.ranges {
                Some(Ok(v)) => Some(
                    v.iter()
                        .filter_map(|i| match i {
                            ListItem::Range(a, b) => Some((*a, *b)),
                            _ => None,
                        })
                        .collect(),
                ),
                Some(Err(e)) => {
                    self.err(format!("{at}: range list error {e:?}"));
                    return;
                }
                None => None,
            };
            self.stats.ranges += resolved.len();
            if self.dwo {
                // The resolved list must decode; llvm-dwarfdump's view is
                // compared with base address indices read as 0.
                if mine.is_none() {
                    self.err(format!("{at}: no ranges decoded"));
                }
                match &m.unresolved_ranges {
                    Some(u) => {
                        self.eq(&format!("{at} unresolved ranges"), u, &resolved);
                    }
                    None => {
                        let n = mine.map(|x| x.len());
                        self.eq(&format!("{at} range count"), n, Some(resolved.len()));
                    }
                }
            } else {
                self.eq(&format!("{at} ranges"), mine, Some(resolved));
            }
        } else if is_loc_attr(m.attr.name) {
            if !raw.is_empty() {
                let mine: Option<Vec<(String, Vec<u64>)>> = match &m.raw_locs {
                    Some(Ok(v)) => Some(
                        v.iter()
                            .filter_map(|i| match i {
                                ListItem::Raw(k, vals) if *k != "DW_LLE_end_of_list" => {
                                    Some((k.to_string(), vals.clone()))
                                }
                                _ => None,
                            })
                            .collect(),
                    ),
                    Some(Err(e)) => {
                        self.err(format!("{at}: location list error {e:?}"));
                        return;
                    }
                    None => None,
                };
                self.stats.locs += raw.len();
                self.eq(&format!("{at} raw locations"), mine, Some(raw));
            } else {
                let mine: Option<(Vec<(u64, u64)>, usize)> = match &m.locs {
                    Some(Ok(v)) => Some((
                        v.iter()
                            .filter_map(|i| match i {
                                ListItem::Range(a, b) => Some((*a, *b)),
                                _ => None,
                            })
                            .collect(),
                        v.iter().filter(|i| **i == ListItem::Default).count(),
                    )),
                    Some(Err(e)) => {
                        self.err(format!("{at}: location list error {e:?}"));
                        return;
                    }
                    None => None,
                };
                self.stats.locs += resolved.len() + defaults;
                self.eq(&format!("{at} locations"), mine, Some((resolved, defaults)));
            }
        }
    }
}

/// Checks one file (an executable, object or `.dwo`) against
/// `llvm-dwarfdump`. Returns the statistics, or the list of mismatches.
fn check_file(path: &Path, names: &Names, skel: Option<&Skeleton>) -> Result<Stats, Vec<String>> {
    let out = Command::new("llvm-dwarfdump")
        .args(["-v", "--debug-info", "--debug-types"])
        .arg(path)
        .output()
        .expect("llvm-dwarfdump runs");
    let text = String::from_utf8_lossy(&out.stdout);
    let theirs = parse_llvm(&text);
    let s = Sects::load(path).expect("readable ELF");
    let mut cmp = Cmp {
        names,
        dwo: s.is_dwo,
        file: path.display().to_string(),
        errors: Vec::new(),
        stats: Stats::default(),
    };
    for sec in [".debug_info", ".debug_types"] {
        let mine = walk_section(&s, sec, usize::MAX, skel);
        let empty = Vec::new();
        let l = theirs.get(sec).unwrap_or(&empty);
        cmp.eq(&format!("{sec} unit count"), mine.len(), l.len());
        for (m, t) in mine.iter().zip(l) {
            cmp.unit(sec, m, t);
        }
    }
    if cmp.errors.is_empty() {
        Ok(cmp.stats)
    } else {
        Err(cmp.errors)
    }
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok_and(|o| o.status.success())
}

struct Config {
    compiler: &'static str,
    source: &'static str,
    flags: &'static [&'static str],
}

fn configs() -> Vec<Config> {
    let debug: [&'static [&'static str]; 9] = [
        &["-g"],
        &["-gdwarf-4"],
        &["-gdwarf-5"],
        &["-gdwarf-4", "-gsplit-dwarf"],
        &["-gdwarf-5", "-gsplit-dwarf"],
        &["-gdwarf-5", "-gdwarf64"],
        &["-gdwarf-4", "-fdebug-types-section"],
        &["-gdwarf-5", "-fdebug-types-section"],
        &["-gdwarf-5", "-gsplit-dwarf", "-fdebug-types-section"],
    ];
    let mut v = Vec::new();
    for (compiler, source) in [
        ("gcc", "prog.c"),
        ("clang", "prog.c"),
        ("g++", "prog.cc"),
        ("clang++", "prog.cc"),
    ] {
        for flags in debug {
            v.push(Config { compiler, source, flags });
        }
    }
    v
}

#[test]
fn compilers_against_llvm_dwarfdump() {
    if !have("llvm-dwarfdump") {
        eprintln!("llvm-dwarfdump missing; skipping");
        return;
    }
    let names = Names::load();
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-dwarf-oracle");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let cfgs = configs();
    let failures = Mutex::new(Vec::<String>::new());
    let totals = Mutex::new((0usize, Stats::default()));
    let skipped = Mutex::new(Vec::<String>::new());
    std::thread::scope(|scope| {
        for (i, cfg) in cfgs.iter().enumerate() {
            for opt in ["-O0", "-O2"] {
                let (names, data, root, failures, totals, skipped) = (&names, &data, &root, &failures, &totals, &skipped);
                scope.spawn(move || {
                    if !have(cfg.compiler) {
                        skipped.lock().unwrap().push(cfg.compiler.to_string());
                        return;
                    }
                    let dir = root.join(format!("{i}{opt}"));
                    std::fs::create_dir_all(&dir).unwrap();
                    let exe = dir.join("prog");
                    let st = Command::new(cfg.compiler)
                        .current_dir(&dir)
                        .args(cfg.flags)
                        .arg(opt)
                        .arg("-gz=none")
                        .arg(data.join(cfg.source))
                        .arg("-o")
                        .arg(&exe)
                        .output()
                        .unwrap();
                    if !st.status.success() {
                        failures.lock().unwrap().push(format!(
                            "{} {:?} {opt} failed to compile: {}",
                            cfg.compiler,
                            cfg.flags,
                            String::from_utf8_lossy(&st.stderr)
                        ));
                        return;
                    }
                    let mut files = vec![exe.clone()];
                    for e in std::fs::read_dir(&dir).unwrap() {
                        let p = e.unwrap().path();
                        if p.extension().is_some_and(|x| x == "dwo") {
                            files.push(p);
                        }
                    }
                    let skel = Skeleton::from_file(&Sects::load(&exe).unwrap());
                    for f in files {
                        let sk = if f == exe { None } else { Some(&skel) };
                        match check_file(&f, names, sk) {
                            Ok(s) => {
                                let mut t = totals.lock().unwrap();
                                t.0 += 1;
                                t.1.units += s.units;
                                t.1.dies += s.dies;
                                t.1.attrs += s.attrs;
                                t.1.values += s.values;
                                t.1.ranges += s.ranges;
                                t.1.locs += s.locs;
                            }
                            Err(errs) => {
                                let mut fl = failures.lock().unwrap();
                                fl.push(format!("{} {:?} {opt}:", cfg.compiler, cfg.flags));
                                fl.extend(errs);
                            }
                        }
                    }
                });
            }
        }
    });
    let sk = skipped.into_inner().unwrap();
    if !sk.is_empty() {
        eprintln!("skipped configurations, compiler missing: {sk:?}");
    }
    let (files, s) = totals.into_inner().unwrap();
    eprintln!(
        "oracle: {files} files, {} units, {} entries, {} attributes ({} values checked), {} ranges, {} location entries",
        s.units, s.dies, s.attrs, s.values, s.ranges, s.locs
    );
    let f = failures.into_inner().unwrap();
    assert!(f.is_empty(), "mismatches:\n{}", f.join("\n"));
    assert!(files > 0 || !sk.is_empty());
}

/// Debug info shipped on this system (debuginfo packages, toolchains), plus
/// `LDB_DWARF_EXTRA`. Large files are checked only up to a size limit, to
/// keep `llvm-dwarfdump -v` output manageable.
#[test]
fn system_files_against_llvm_dwarfdump() {
    if !have("llvm-dwarfdump") {
        eprintln!("llvm-dwarfdump missing; skipping");
        return;
    }
    let names = Names::load();
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(extra) = std::env::var("LDB_DWARF_EXTRA") {
        candidates.extend(extra.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    }
    for dir in ["/usr/lib/debug/usr/lib64", "/usr/lib/debug/usr/bin", "/usr/lib/debug/lib64"] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
            v.sort();
            candidates.extend(v.into_iter().filter(|p| p.extension().is_some_and(|x| x == "debug")).take(5));
        }
    }
    // A Rust program: another producer, with its own kinds of entries.
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-dwarf-rust");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("r.rs");
    std::fs::write(
        &src,
        "enum E { A(u8), B { x: i64, y: String }, C }\n\
         fn f(e: &E) -> usize { match e { E::A(v) => *v as usize, E::B { x, y } => *x as usize + y.len(), E::C => 0 } }\n\
         fn main() { let v = vec![E::A(1), E::B { x: 2, y: \"s\".into() }, E::C]; \
         let s: usize = v.iter().map(f).sum(); let c = |k: usize| k * s; println!(\"{}\", c(3)); }\n",
    )
    .unwrap();
    for (name, flags) in [("rust-opt0", &["-g", "-Copt-level=0"][..]), ("rust-dwarf5", &["-g", "-Zdwarf-version=5"][..])] {
        let exe = dir.join(name);
        let ok = Command::new("rustc")
            .args(flags)
            .arg(&src)
            .arg("-o")
            .arg(&exe)
            .env("RUSTC_BOOTSTRAP", "1")
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            candidates.push(exe);
        }
    }
    let mut checked = 0;
    for p in candidates {
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        if meta.len() > 64 << 20 {
            eprintln!("{}: larger than 64 MiB; skipping", p.display());
            continue;
        }
        let Some(s) = Sects::load(&p) else { continue };
        if s.get(".debug_info").is_empty() {
            eprintln!("{}: no uncompressed .debug_info; skipping", p.display());
            continue;
        }
        match check_file(&p, &names, None) {
            Ok(st) => {
                eprintln!("{}: {} units, {} entries, {} attributes", p.display(), st.units, st.dies, st.attrs);
                checked += 1;
            }
            Err(errs) => panic!("{}:\n{}", p.display(), errs.join("\n")),
        }
    }
    if checked == 0 {
        eprintln!("no system files with debug info found; nothing checked");
    }
}
