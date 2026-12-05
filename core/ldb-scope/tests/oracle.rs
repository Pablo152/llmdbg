//! Differential test against gdb (and llvm-dwarfdump) on C and C++ programs
//! compiled with gcc and clang, -O0 and -O2, DWARF 4 and 5.
//!
//! Compared, per binary:
//! - scopes: at every line-table address of the program's units (and the
//!   byte after a third of them), the chain of scopes from the innermost
//!   with each scope's kind, function and variable names, against gdb's
//!   block chain (`gdb.block_for_pc`; gdb makes no block for a lexical block
//!   without variables, so such scopes of ours are dropped first);
//! - live stops: breakpoints on every line with code and every function; at
//!   each stop, every frame's arguments and locals and which are optimized
//!   out, against gdb's frames (inline frames included; callers looked up at
//!   the return address minus one);
//! - location lists: the expression we select at a pc against
//!   llvm-dwarfdump's entry covering it (range and operation names);
//! - line breakpoints: for every line of every source file, gdb's `break
//!   file:line` locations against `line_addresses` composed as the daemon
//!   will (`common::gdb_like_breakpoints`), and against the raw answer;
//! - function breakpoints: `break function` against `after_prologue`.
//!
//! The report (printed with `--nocapture`) gives agreement counts and every
//! class of difference with examples. Skips if gdb or a compiler is missing.

mod common;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use ldb_dwarf::consts::*;
use ldb_line::{LineProgram, Registers};
use ldb_scope::attrs::{collect, pc_hit, resolve};
use ldb_scope::lines::{
    after_prologue, line_addresses, matching_files, RULE_ENTRY, RULE_PROLOGUE_END,
    RULE_SECOND_LINE, RULE_SECOND_ROW,
};
use ldb_scope::*;
use ldb_symbols::attrs::name_ref;

fn have(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

struct Config {
    label: &'static str,
    cc: &'static str,
    flags: &'static [&'static str],
    srcs: &'static [&'static str],
    /// Source files whose lines are queried.
    files: &'static [&'static str],
}

const C1: &[&str] = &["scope.c"];
const CXX: &[&str] = &["scope.cc"];
const TWO: &[&str] = &["main2.c", "util.c"];
const TWO_FILES: &[&str] = &["main2.c", "util.c", "util.h"];

const CONFIGS: &[Config] = &[
    Config {
        label: "gcc-O0-v4",
        cc: "gcc",
        flags: &["-O0", "-gdwarf-4"],
        srcs: C1,
        files: C1,
    },
    Config {
        label: "gcc-O0-v5",
        cc: "gcc",
        flags: &["-O0", "-gdwarf-5"],
        srcs: C1,
        files: C1,
    },
    Config {
        label: "gcc-O2-v4",
        cc: "gcc",
        flags: &["-O2", "-gdwarf-4"],
        srcs: C1,
        files: C1,
    },
    Config {
        label: "gcc-O2-v5",
        cc: "gcc",
        flags: &["-O2", "-gdwarf-5"],
        srcs: C1,
        files: C1,
    },
    Config {
        label: "clang-O0-v5",
        cc: "clang",
        flags: &["-O0", "-gdwarf-5"],
        srcs: C1,
        files: C1,
    },
    Config {
        label: "clang-O2-v4",
        cc: "clang",
        flags: &["-O2", "-gdwarf-4"],
        srcs: C1,
        files: C1,
    },
    Config {
        label: "clang-O2-v5",
        cc: "clang",
        flags: &["-O2", "-gdwarf-5"],
        srcs: C1,
        files: C1,
    },
    Config {
        label: "g++-O0-v5",
        cc: "g++",
        flags: &["-O0", "-gdwarf-5"],
        srcs: CXX,
        files: CXX,
    },
    Config {
        label: "g++-O2-v4",
        cc: "g++",
        flags: &["-O2", "-gdwarf-4"],
        srcs: CXX,
        files: CXX,
    },
    Config {
        label: "g++-O2-v5",
        cc: "g++",
        flags: &["-O2", "-gdwarf-5"],
        srcs: CXX,
        files: CXX,
    },
    Config {
        label: "clang++-O0-v4",
        cc: "clang++",
        flags: &["-O0", "-gdwarf-4"],
        srcs: CXX,
        files: CXX,
    },
    Config {
        label: "clang++-O2-v5",
        cc: "clang++",
        flags: &["-O2", "-gdwarf-5"],
        srcs: CXX,
        files: CXX,
    },
    Config {
        label: "gcc-O2-v5-two",
        cc: "gcc",
        flags: &["-O2", "-gdwarf-5"],
        srcs: TWO,
        files: TWO_FILES,
    },
    Config {
        label: "clang-O2-v4-two",
        cc: "clang",
        flags: &["-O2", "-gdwarf-4"],
        srcs: TWO,
        files: TWO_FILES,
    },
];

fn compile(c: &Config, dir: &Path) -> Option<PathBuf> {
    let out = dir.join("bin");
    let mut cmd = Command::new(c.cc);
    cmd.current_dir(dir)
        .args(c.flags)
        .args(["-g", "-no-pie", "-fno-pie", "-o"])
        .arg(&out);
    for s in c.srcs {
        cmd.arg(data(s));
    }
    let o = cmd.output().ok()?;
    if !o.status.success() {
        eprintln!(
            "{}: compile failed: {}",
            c.label,
            String::from_utf8_lossy(&o.stderr)
        );
        return None;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Tallies

#[derive(Default)]
struct Tally {
    total: usize,
    agree: usize,
    classes: BTreeMap<String, (usize, Vec<String>)>,
}

impl Tally {
    fn ok(&mut self) {
        self.total += 1;
        self.agree += 1;
    }
    fn diff(&mut self, class: String, example: String) {
        self.total += 1;
        let e = self.classes.entry(class).or_default();
        e.0 += 1;
        if e.1.len() < 3 {
            e.1.push(example);
        }
    }
    fn merge(&mut self, label: &str, o: Tally) {
        self.total += o.total;
        self.agree += o.agree;
        for (k, (n, ex)) in o.classes {
            let e = self.classes.entry(k).or_default();
            e.0 += n;
            for x in ex {
                if e.1.len() < 3 {
                    e.1.push(format!("[{label}] {x}"));
                }
            }
        }
    }
    fn print(&self, title: &str) {
        eprintln!("\n== {title}: {}/{} agree", self.agree, self.total);
        for (k, (n, ex)) in &self.classes {
            eprintln!("  {n:6}  {k}");
            for x in ex {
                eprintln!("            e.g. {x}");
            }
        }
    }
}

#[derive(Default)]
struct Report {
    scopes: Tally,
    live_frames: Tally,
    live_vars: Tally,
    loclists: Tally,
    lines: Tally,
    lines_raw: Tally,
    funcs: Tally,
    funcs_rule: BTreeMap<String, usize>,
    pcs: usize,
    stops: usize,
}

// ---------------------------------------------------------------------------
// Our side

struct OurUnit {
    ctx: UnitCtx,
    stmt_list: u64,
    comp_dir: Vec<u8>,
}

struct Prog<'a> {
    bin: &'a Bin,
    units: Vec<OurUnit>,
    /// GCC units with location lists: gdb puts function breakpoints at the
    /// entry there (`locations_valid`).
    entry_only: bool,
}

impl<'a> Prog<'a> {
    fn resolver(&self, i: usize) -> Resolver<'_> {
        self.units[i].ctx.resolver(self.bin.sections()).unwrap()
    }
    fn program(&self, i: usize) -> Option<LineProgram<'_>> {
        LineProgram::parse(
            self.bin.sec(".debug_line"),
            self.units[i].stmt_list as usize,
            self.bin.sec(".debug_line_str"),
            self.bin.sec(".debug_str"),
        )
        .ok()
    }
    /// The records at `pc` from the first unit that has a function there.
    fn items(&self, pc: u64) -> (Option<usize>, Vec<Item>) {
        for i in 0..self.units.len() {
            match scope_items(self.resolver(i), pc, 0, 0) {
                Ok(v) if !v.is_empty() => return (Some(i), v),
                Ok(_) => {}
                Err(e) => panic!("scope walk failed at {pc:#x}: {e:?}"),
            }
        }
        (None, Vec::new())
    }
}

fn rows(p: LineProgram<'_>) -> Vec<Registers> {
    let mut v = Vec::new();
    let mut regs = p.initial_registers();
    let mut off = p.program_offset();
    while off < p.program_end() {
        let Ok(s) = p.step(regs, off) else { break };
        if let Some(r) = s.row {
            v.push(r);
        }
        regs = s.regs;
        off = s.next;
    }
    v
}

struct Func {
    name: String,
    gdb_name: String,
    entry: u64,
    low: u64,
    high: u64,
    unit: usize,
}

/// Every subprogram with code in unit `i`.
fn functions(prog: &Prog<'_>, i: usize) -> Vec<Func> {
    let r = prog.resolver(i);
    let secs = r.secs;
    let mut v = Vec::new();
    let mut off = r.unit.header.entries_off;
    let mut turns = 0;
    while off < r.unit.data.len() && turns < 1_000_000 {
        turns += 1;
        let Ok(d) = r.unit.die_at(off) else { break };
        if d.is_null() {
            off = d.attrs_off;
            continue;
        }
        let Ok((a, end)) = collect(r.unit, d) else {
            break;
        };
        off = end;
        if d.tag != DW_TAG_subprogram {
            continue;
        }
        let Ok(h0) = pc_hit(r, a, 0) else { continue };
        if !h0.has_pc {
            continue;
        }
        let Ok(h) = pc_hit(r, a, h0.entry) else {
            continue;
        };
        if !h.contains {
            continue;
        }
        let Ok((m, _)) = resolve(r, a) else { continue };
        let name = text(secs, name_ref(r, m.base.has_name, m.base.name).unwrap());
        let linkage = text(
            secs,
            name_ref(r, m.base.has_linkage, m.base.linkage).unwrap(),
        );
        let gdb_name = if linkage.is_empty() {
            name.clone()
        } else {
            linkage
        };
        v.push(Func {
            name,
            gdb_name,
            entry: h.entry,
            low: h.low,
            high: h.high,
            unit: i,
        });
    }
    v
}

/// Our chain at a pc as (kind, function name, sorted variable names),
/// without lexical blocks that have no variables.
type Chain = Vec<(char, String, Vec<String>)>;

fn var_tag(v: &Var, secs: ldb_dwarf::Sections<'_>) -> Option<String> {
    if v.kind == VAR_UNSPECIFIED || v.name.is_none() {
        return None;
    }
    let t = if v.kind == VAR_PARAMETER { 'A' } else { 'L' };
    Some(format!("{t}:{}", text(secs, v.name)))
}

fn our_chain(secs: ldb_dwarf::Sections<'_>, items: &[Item]) -> Chain {
    let mut out: Chain = Vec::new();
    for it in items {
        match it {
            Item::Scope(s) => {
                let k = match s.kind {
                    SCOPE_FUNCTION => 'F',
                    SCOPE_INLINED => 'I',
                    _ => 'B',
                };
                out.push((k, text(secs, s.name), Vec::new()));
            }
            Item::Var(v) => {
                if let Some(t) = var_tag(v, secs) {
                    out.last_mut().unwrap().2.push(t);
                }
            }
        }
    }
    for c in out.iter_mut() {
        c.2.sort();
    }
    out.retain(|c| c.0 != 'B' || !c.2.is_empty());
    out
}

fn name_matches(ours: &str, gdb: &str) -> bool {
    if ours.is_empty() {
        return gdb == "-" || gdb.is_empty();
    }
    gdb.contains(&ours.replace(' ', "_"))
}

fn compare_chains(ours: &Chain, gdb: &Chain) -> Option<String> {
    if ours.len() != gdb.len() {
        let ok: Vec<char> = ours.iter().map(|c| c.0).collect();
        let gk: Vec<char> = gdb.iter().map(|c| c.0).collect();
        return Some(format!("scope count: ours {ok:?} gdb {gk:?}"));
    }
    for (o, g) in ours.iter().zip(gdb) {
        if o.0 != g.0 {
            return Some(format!("scope kind: ours {} gdb {}", o.0, g.0));
        }
        if !name_matches(&o.1, &g.1) {
            return Some("function name".to_string());
        }
        if o.2 != g.2 {
            let os: BTreeSet<&String> = o.2.iter().collect();
            let gs: BTreeSet<&String> = g.2.iter().collect();
            let only_o: Vec<_> = os.difference(&gs).collect();
            let only_g: Vec<_> = gs.difference(&os).collect();
            return Some(format!(
                "names in {}-scope: ours-only {only_o:?} gdb-only {only_g:?}",
                o.0
            ));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// gdb

fn run_gdb(bin: &Path, dir: &Path, mode: &str, req: &str) -> String {
    let req_path = dir.join(format!("req-{mode}.txt"));
    let out_path = dir.join(format!("out-{mode}.txt"));
    std::fs::write(&req_path, req).unwrap();
    let _ = std::fs::remove_file(&out_path);
    let o = Command::new("gdb")
        .args(["-batch", "-nx", "-x"])
        .arg(data("oracle.py"))
        .arg(bin)
        .env("LDB_REQ", &req_path)
        .env("LDB_OUT", &out_path)
        .env("LDB_MODE", mode)
        .current_dir(dir)
        .output()
        .unwrap();
    let text = std::fs::read_to_string(&out_path).unwrap_or_default();
    assert!(
        text.ends_with("DONE\n"),
        "gdb {mode} run did not finish: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    text
}

fn hex(s: &str) -> u64 {
    u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap()
}

/// gdb's breakpoint locations: (address, line gdb chose).
type Locs = Vec<(u64, u64)>;

struct Static {
    chains: HashMap<u64, Chain>,
    lines: HashMap<(String, u64), Option<Locs>>,
    funcs: HashMap<String, Option<Locs>>,
}

fn locs(w: &[&str]) -> Locs {
    w.iter()
        .filter(|x| !x.is_empty())
        .map(|x| {
            let (a, l) = x.split_once(':').unwrap();
            (hex(a), l.parse().unwrap())
        })
        .collect()
}

fn parse_static(text: &str) -> Static {
    let mut s = Static {
        chains: HashMap::new(),
        lines: HashMap::new(),
        funcs: HashMap::new(),
    };
    let mut cur: Option<(u64, Chain)> = None;
    for l in text.lines() {
        let w: Vec<&str> = l.split(' ').collect();
        match w[0] {
            "PC" => cur = Some((hex(w[1]), Vec::new())),
            "B" => {
                let k = w[1].chars().next().unwrap();
                let bar = w.iter().position(|x| *x == "|").unwrap();
                let mut names: Vec<String> = w[bar + 1..]
                    .iter()
                    .filter(|x| !x.is_empty())
                    .map(|x| x.to_string())
                    .collect();
                names.sort();
                cur.as_mut().unwrap().1.push((k, w[4].to_string(), names));
            }
            "ENDPC" => {
                let (pc, c) = cur.take().unwrap();
                s.chains.insert(pc, c);
            }
            "LINE" => {
                let v = if w[3] == "ok" {
                    Some(locs(&w[4..]))
                } else {
                    None
                };
                s.lines.insert((w[1].to_string(), w[2].parse().unwrap()), v);
            }
            "FUNC" => {
                let v = if w[2] == "ok" {
                    Some(locs(&w[3..]))
                } else {
                    None
                };
                s.funcs.insert(w[1].to_string(), v);
            }
            _ => {}
        }
    }
    s
}

struct GFrame {
    inline: bool,
    pc: u64,
    func: String,
    syms: Vec<(String, u8)>,
}

fn parse_live(text: &str) -> Vec<Vec<GFrame>> {
    let mut stops = Vec::new();
    let mut cur: Vec<GFrame> = Vec::new();
    for l in text.lines() {
        let w: Vec<&str> = l.split(' ').collect();
        match w[0] {
            "STOP" => cur.clear(),
            "FRAME" => cur.push(GFrame {
                inline: w[2] == "I",
                pc: hex(w[3]),
                func: w[4].to_string(),
                syms: Vec::new(),
            }),
            "SYM" => {
                let i: usize = w[1].parse().unwrap();
                cur[i]
                    .syms
                    .push((format!("{}:{}", w[2], w[3]), w[4].parse().unwrap()));
            }
            "ENDSTOP" => stops.push(std::mem::take(&mut cur)),
            _ => {}
        }
    }
    stops
}

// ---------------------------------------------------------------------------
// llvm-dwarfdump location lists

/// DIE offset -> location list entries (begin, end, operation names).
type Lists = HashMap<u64, Vec<(u64, u64, Vec<String>)>>;

fn dwarfdump_lists(bin: &Path) -> Lists {
    let mut m: Lists = HashMap::new();
    let Ok(o) = Command::new("llvm-dwarfdump")
        .arg("--debug-info")
        .arg(bin)
        .output()
    else {
        return m;
    };
    let text = String::from_utf8_lossy(&o.stdout);
    let mut die = 0u64;
    let mut in_loc = false;
    for line in text.lines() {
        let t = line.trim();
        if let Some((off, rest)) = t.split_once(':') {
            if off.starts_with("0x") && off.len() == 10 && rest.trim().starts_with("DW_TAG") {
                die = hex(off);
                in_loc = false;
                continue;
            }
        }
        if t.starts_with("DW_AT_location") {
            in_loc = true;
            continue;
        }
        if t.starts_with("DW_AT_") || t.is_empty() {
            in_loc = false;
            continue;
        }
        if !in_loc {
            continue;
        }
        let (range, ops) = if let Some(rest) = t.strip_prefix("<default>:") {
            ((0, u64::MAX), rest)
        } else if t.starts_with('[') {
            let Some((r, ops)) = t.split_once("):") else {
                continue;
            };
            let r = r.trim_start_matches('[');
            let Some((a, b)) = r.split_once(", ") else {
                continue;
            };
            ((hex(a), hex(b)), ops)
        } else {
            continue;
        };
        m.entry(die)
            .or_default()
            .push((range.0, range.1, op_tokens(ops)));
    }
    m
}

fn op_tokens(s: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find("DW_OP_") {
        let tail = &rest[i..];
        let n = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(tail.len());
        v.push(tail[..n].to_string());
        rest = &tail[n..];
    }
    v
}

fn op_name(b: u8) -> String {
    let fixed = match b {
        0x03 => "addr",
        0x06 => "deref",
        0x08 => "const1u",
        0x09 => "const1s",
        0x0a => "const2u",
        0x0b => "const2s",
        0x0c => "const4u",
        0x0d => "const4s",
        0x0e => "const8u",
        0x0f => "const8s",
        0x10 => "constu",
        0x11 => "consts",
        0x12 => "dup",
        0x13 => "drop",
        0x14 => "over",
        0x15 => "pick",
        0x16 => "swap",
        0x17 => "rot",
        0x19 => "abs",
        0x1a => "and",
        0x1b => "div",
        0x1c => "minus",
        0x1d => "mod",
        0x1e => "mul",
        0x1f => "neg",
        0x20 => "not",
        0x21 => "or",
        0x22 => "plus",
        0x23 => "plus_uconst",
        0x24 => "shl",
        0x25 => "shr",
        0x26 => "shra",
        0x27 => "xor",
        0x28 => "bra",
        0x29 => "eq",
        0x2a => "ge",
        0x2b => "gt",
        0x2c => "le",
        0x2d => "lt",
        0x2e => "ne",
        0x2f => "skip",
        0x90 => "regx",
        0x91 => "fbreg",
        0x92 => "bregx",
        0x93 => "piece",
        0x94 => "deref_size",
        0x96 => "nop",
        0x9b => "form_tls_address",
        0x9c => "call_frame_cfa",
        0x9d => "bit_piece",
        0x9e => "implicit_value",
        0x9f => "stack_value",
        0xa0 => "implicit_pointer",
        0xa1 => "addrx",
        0xa3 => "entry_value",
        0xa4 => "const_type",
        0xa5 => "regval_type",
        0xa6 => "deref_type",
        0xa8 => "convert",
        0xa9 => "reinterpret",
        0xe0 => "GNU_push_tls_address",
        0xf2 => "GNU_implicit_pointer",
        0xf3 => "GNU_entry_value",
        0xf4 => "GNU_const_type",
        0xf5 => "GNU_regval_type",
        0xf6 => "GNU_deref_type",
        0xf7 => "GNU_convert",
        0xfa => "GNU_parameter_ref",
        _ => "",
    };
    if !fixed.is_empty() {
        return format!("DW_OP_{fixed}");
    }
    match b {
        0x30..=0x4f => format!("DW_OP_lit{}", b - 0x30),
        0x50..=0x6f => format!("DW_OP_reg{}", b - 0x50),
        0x70..=0x8f => format!("DW_OP_breg{}", b - 0x70),
        _ => format!("DW_OP_{b:#x}"),
    }
}

/// Operation names of an expression, sub-expressions of entry values
/// flattened in place (as llvm-dwarfdump prints them).
fn our_ops(e: &[u8], enc: ldb_expr::Encoding, out: &mut Vec<String>) {
    let mut off = 0;
    while off < e.len() {
        let Ok((op, next)) = ldb_expr::op::op_at(e, off, enc) else {
            out.push("?".into());
            return;
        };
        out.push(op_name(e[off]));
        if let ldb_expr::op::Op::EntryValue(o, n) = op {
            our_ops(&e[o..o + n], enc, out);
        }
        if next <= off {
            return;
        }
        off = next;
    }
}

// ---------------------------------------------------------------------------
// One configuration

fn run_config(c: &Config) -> Option<Report> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("ldb-scope-oracle")
        .join(c.label);
    std::fs::create_dir_all(&dir).unwrap();
    let path = compile(c, &dir)?;
    let bin = Bin::load(&path).unwrap();
    let secs = bin.sections();
    let mut units = Vec::new();
    for off in unit_offsets(secs.info) {
        let Some(ctx) = UnitCtx::new(secs, off) else {
            continue;
        };
        let Some(r) = ctx.resolver(secs) else {
            continue;
        };
        let Some((stmt_list, comp_dir, name)) = unit_line_info(r) else {
            continue;
        };
        if !c.srcs.iter().any(|s| name.ends_with(s)) {
            continue;
        }
        units.push(OurUnit {
            ctx,
            stmt_list,
            comp_dir,
        });
    }
    let producer_gnu = c.cc.starts_with("g");
    let has_lists = !bin.sec(".debug_loc").is_empty() || !bin.sec(".debug_loclists").is_empty();
    let prog = Prog {
        bin: &bin,
        units,
        entry_only: producer_gnu && has_lists,
    };
    let mut rep = Report::default();

    // Requests: pcs, lines, functions.
    let mut pcs: BTreeSet<u64> = BTreeSet::new();
    for i in 0..prog.units.len() {
        let p = prog.program(i).unwrap();
        let rs = rows(p);
        for (k, r) in rs.iter().enumerate() {
            if r.end_sequence || r.address == 0 {
                continue;
            }
            pcs.insert(r.address);
            if k % 3 == 0 {
                pcs.insert(r.address + 1);
            }
        }
    }
    let mut funcs = Vec::new();
    for i in 0..prog.units.len() {
        funcs.extend(functions(&prog, i));
    }
    let mut req = String::new();
    for pc in &pcs {
        req.push_str(&format!("pc {pc:#x}\n"));
    }
    let mut line_counts = Vec::new();
    for f in c.files {
        let n = std::fs::read_to_string(data(f)).unwrap().lines().count() as u64;
        line_counts.push((f.to_string(), n));
        for l in 1..=n + 1 {
            req.push_str(&format!("line {f} {l}\n"));
        }
    }
    for f in &funcs {
        req.push_str(&format!("func {}\n", f.gdb_name));
    }
    let st = parse_static(&run_gdb(&path, &dir, "static", &req));
    let lists = dwarfdump_lists(&path);

    // Scopes at every pc, and the location lists selected there.
    for &pc in &pcs {
        let (ui, items) = prog.items(pc);
        let ours = our_chain(secs, &items);
        let gdb = st.chains.get(&pc).cloned().unwrap_or_default();
        rep.pcs += 1;
        match compare_chains(&ours, &gdb) {
            None => rep.scopes.ok(),
            Some(class) => rep
                .scopes
                .diff(class, format!("pc {pc:#x} ours {ours:?} gdb {gdb:?}")),
        }
        if let Some(ui) = ui {
            check_lists(&prog, ui, pc, &items, &lists, &mut rep.loclists);
        }
    }

    // Line breakpoints.
    for (f, n) in &line_counts {
        for l in 1..=n + 1 {
            let gdb = st
                .lines
                .get(&(f.clone(), l))
                .cloned()
                .flatten()
                .unwrap_or_default();
            let mut ours: BTreeSet<u64> = BTreeSet::new();
            let mut raw: BTreeSet<u64> = BTreeSet::new();
            let mut our_line = 0;
            for i in 0..prog.units.len() {
                let Some(p) = prog.program(i) else { continue };
                let u = &prog.units[i];
                let fs = matching_files(p, f.as_bytes(), &u.comp_dir).unwrap();
                if fs.count == 0 {
                    continue;
                }
                let (v, got) = gdb_like_breakpoints(
                    prog.resolver(i),
                    p,
                    f.as_bytes(),
                    &u.comp_dir,
                    l,
                    prog.entry_only,
                )
                .unwrap();
                // The crate's composition must agree with the reference one.
                let mut path = [ldb_scope::scope::EMPTY_ENTRY; 64];
                let (mut out, mut seen) = ([0u64; 1024], [0u64; 1024]);
                let b = ldb_scope::breakpoints::line_breakpoints(
                    prog.resolver(i),
                    p,
                    f.as_bytes(),
                    &u.comp_dir,
                    l,
                    prog.entry_only,
                    &mut path,
                    &mut out,
                    &mut seen,
                )
                .unwrap();
                assert_eq!(
                    &out[..b.count],
                    &v[..],
                    "line_breakpoints differs from the reference at {f}:{l}"
                );
                assert_eq!((b.line, b.exact), (got.line, got.exact));
                if !v.is_empty() {
                    our_line = got.line;
                }
                ours.extend(v);
                let mut buf = [0u64; 256];
                let got = line_addresses(p, f.as_bytes(), &u.comp_dir, l, false, &mut buf).unwrap();
                raw.extend(&buf[..got.count]);
            }
            let g: BTreeSet<u64> = gdb.iter().map(|x| x.0).collect();
            let glines: BTreeSet<u64> = gdb.iter().map(|x| x.1).collect();
            let ex = format!(
                "{f}:{l} ours {:x?} (line {our_line}) raw {:x?} gdb {:x?} (lines {glines:?})",
                ours, raw, g
            );
            if ours == g {
                rep.lines.ok();
            } else if raw.iter().any(|a| file_switch_at(&prog, *a)) {
                rep.lines.diff(FILE_SWITCH.into(), ex.clone());
            } else {
                rep.lines
                    .diff(line_class(&ours, &g, our_line, &glines), ex.clone());
            }
            if raw == g {
                rep.lines_raw.ok();
            } else {
                rep.lines_raw
                    .diff(line_class(&raw, &g, 0, &BTreeSet::new()), ex);
            }
        }
    }

    // Function breakpoints.
    for f in &funcs {
        let Some(p) = prog.program(f.unit) else {
            continue;
        };
        let pe = after_prologue(p, p.program_offset(), f.entry, f.high).unwrap();
        let rule = match pe.rule {
            RULE_PROLOGUE_END => "prologue_end",
            RULE_SECOND_LINE => "second line",
            RULE_SECOND_ROW => "second row",
            RULE_ENTRY => "entry",
            _ => "?",
        };
        *rep.funcs_rule.entry(rule.to_string()).or_default() += 1;
        let ours = if prog.entry_only { f.entry } else { pe.address };
        let gdb = st.funcs.get(&f.gdb_name).cloned().flatten();
        let all: Vec<u64> = gdb
            .clone()
            .unwrap_or_default()
            .iter()
            .map(|x| x.0)
            .collect();
        let inside: Vec<u64> = all
            .iter()
            .copied()
            .filter(|a| *a >= f.low && *a < f.high)
            .collect();
        let ex = format!(
            "{} entry {:#x} ours {:#x} ({rule}) gdb {:x?}",
            f.name, f.entry, ours, all
        );
        if inside.len() == 1 && inside[0] == ours {
            rep.funcs.ok();
        } else if gdb.is_none() {
            rep.funcs
                .diff("gdb cannot break on the linkage name".into(), ex);
        } else if inside.is_empty() {
            rep.funcs
                .diff("gdb has no location in the function's range".into(), ex);
        } else {
            rep.funcs
                .diff(format!("different address (rule {rule})"), ex);
        }
    }

    // Live stops.
    let mut lreq = String::new();
    for ((f, l), v) in &st.lines {
        if v.is_some() {
            lreq.push_str(&format!("line {f} {l}\n"));
        }
    }
    for f in &funcs {
        lreq.push_str(&format!("func {}\n", f.gdb_name));
    }
    let stops = parse_live(&run_gdb(&path, &dir, "live", &lreq));
    for s in &stops {
        rep.stops += 1;
        compare_stop(&prog, s, &mut rep);
    }
    Some(rep)
}

const FILE_SWITCH: &str =
    "gdb drops the rows at an address that a row of another file at the same address follows";

/// True if rows of more than one file share address `a` (gdb then deletes
/// the earlier file's rows there).
fn file_switch_at(prog: &Prog<'_>, a: u64) -> bool {
    for i in 0..prog.units.len() {
        let Some(p) = prog.program(i) else { continue };
        let files: BTreeSet<u64> = rows(p)
            .iter()
            .filter(|r| r.address == a && !r.end_sequence)
            .map(|r| r.file)
            .collect();
        if files.len() > 1 {
            return true;
        }
    }
    false
}

fn line_class(
    ours: &BTreeSet<u64>,
    gdb: &BTreeSet<u64>,
    our_line: u64,
    glines: &BTreeSet<u64>,
) -> String {
    if gdb.is_empty() {
        return "gdb: no code; ours: addresses".into();
    }
    if ours.is_empty() {
        return "ours: none; gdb: addresses".into();
    }
    if our_line != 0 && !glines.contains(&our_line) {
        return "gdb chose another line".into();
    }
    if ours.is_superset(gdb) {
        return "ours has extra addresses".into();
    }
    if gdb.is_superset(ours) {
        return "gdb has extra addresses".into();
    }
    "different addresses".into()
}

fn check_lists(prog: &Prog<'_>, ui: usize, pc: u64, items: &[Item], lists: &Lists, t: &mut Tally) {
    let r = prog.resolver(ui);
    let secs = r.secs;
    let h = r.unit.header;
    let enc = ldb_expr::Encoding {
        version: h.version,
        address_size: h.address_size,
        offset_size: h.offset_size,
    };
    for it in items {
        let Item::Var(v) = it else { continue };
        let Some(entries) = lists.get(&v.die) else {
            continue;
        };
        let covering = entries
            .iter()
            .find(|e| e.0 <= pc && pc < e.1 && e.0 != 0)
            .or_else(|| entries.iter().find(|e| e.0 == 0 && e.1 == u64::MAX));
        let name = text(secs, v.name);
        match (v.loc, covering) {
            (Loc::Expr(e), Some(d)) => {
                let mut ops = Vec::new();
                our_ops(expr_bytes(secs, e).unwrap(), enc, &mut ops);
                if (e.begin, e.end) != (d.0, d.1) {
                    t.diff(
                        "entry range".into(),
                        format!(
                            "{name} at {pc:#x}: ours [{:#x},{:#x}) dwarfdump [{:#x},{:#x})",
                            e.begin, e.end, d.0, d.1
                        ),
                    );
                } else if d.2.is_empty() {
                    t.diff(
                        "llvm-dwarfdump printed no operations (GNU typed-stack ops)".into(),
                        format!("{name} at {pc:#x}: ours {ops:?}"),
                    );
                } else if ops != d.2 {
                    t.diff(
                        "operations".into(),
                        format!("{name} at {pc:#x}: ours {ops:?} dwarfdump {:?}", d.2),
                    );
                } else {
                    t.ok();
                }
            }
            (Loc::OptimizedOut, None) => t.ok(),
            (Loc::OptimizedOut, Some(d)) if d.2.is_empty() => t.ok(),
            (l, d) => t.diff(
                "selection".into(),
                format!("{name} at {pc:#x}: ours {l:?} dwarfdump {d:?}"),
            ),
        }
    }
}

/// What kind of location we gave for a variable gdb could not read.
fn loc_class(prog: &Prog<'_>, ui: usize, l: Loc) -> String {
    let Loc::Expr(e) = l else {
        return format!("{l:?}");
    };
    let r = prog.resolver(ui);
    let h = r.unit.header;
    let enc = ldb_expr::Encoding {
        version: h.version,
        address_size: h.address_size,
        offset_size: h.offset_size,
    };
    let mut ops = Vec::new();
    our_ops(expr_bytes(r.secs, e).unwrap(), enc, &mut ops);
    if ops.iter().any(|o| o.contains("entry_value")) {
        return "an entry value (DW_OP_entry_value: needs the caller's call-site value)".into();
    }
    if ops.iter().any(|o| o == "DW_OP_piece") {
        return "pieces (gdb calls a partly optimized-out value optimized out)".into();
    }
    format!("an expression {ops:?}")
}

fn compare_stop(prog: &Prog<'_>, s: &[GFrame], rep: &mut Report) {
    let secs = prog.bin.sections();
    // Physical frames: inline frames up to and including a normal one.
    let mut groups: Vec<Vec<&GFrame>> = Vec::new();
    let mut cur: Vec<&GFrame> = Vec::new();
    for f in s {
        cur.push(f);
        if !f.inline {
            groups.push(std::mem::take(&mut cur));
        }
    }
    for (k, g) in groups.iter().enumerate() {
        let pc = if k == 0 { g[0].pc } else { g[0].pc - 1 };
        let (ui, items) = prog.items(pc);
        if items.is_empty() {
            continue; // not in our units (libc)
        }
        let ui = ui.unwrap();
        let ours = frames(&items);
        if ours.len() != g.len() {
            let gn: Vec<&str> = g.iter().map(|f| f.func.as_str()).collect();
            rep.live_frames.diff(
                format!("inline frame count: ours {} gdb {}", ours.len(), g.len()),
                format!("pc {pc:#x} gdb {gn:?}"),
            );
            continue;
        }
        for (of, gf) in ours.iter().zip(g) {
            let fname = text(secs, of.function().unwrap().name);
            if !name_matches(&fname, &gf.func) {
                rep.live_frames.diff(
                    "function name".into(),
                    format!("pc {pc:#x} ours {fname} gdb {}", gf.func),
                );
                continue;
            }
            let mut on: BTreeMap<String, bool> = BTreeMap::new();
            let mut locs: BTreeMap<String, Loc> = BTreeMap::new();
            for v in &of.vars {
                if let Some(t) = var_tag(v, secs) {
                    on.insert(t.clone(), matches!(v.loc, Loc::OptimizedOut));
                    locs.insert(t, v.loc);
                }
            }
            let gn: BTreeMap<String, u8> = gf.syms.iter().cloned().collect();
            let ok: BTreeSet<&String> = on.keys().collect();
            let gk: BTreeSet<&String> = gn.keys().collect();
            if ok != gk {
                let only_o: Vec<_> = ok.difference(&gk).collect();
                let only_g: Vec<_> = gk.difference(&ok).collect();
                rep.live_frames.diff(
                    "variable names".into(),
                    format!("pc {pc:#x} {fname}: ours-only {only_o:?} gdb-only {only_g:?}"),
                );
            } else {
                rep.live_frames.ok();
            }
            for (name, oo) in &on {
                let Some(&g) = gn.get(name) else { continue };
                let ex = format!("pc {pc:#x} {fname} {name}");
                match (oo, g) {
                    (true, 1) | (false, 0) => rep.live_vars.ok(),
                    (false, 1) => {
                        let class = format!(
                            "gdb optimized out, ours {}",
                            loc_class(prog, ui, locs[name])
                        );
                        rep.live_vars.diff(class, ex)
                    }
                    (true, 0) => rep
                        .live_vars
                        .diff("ours optimized out, gdb a value".into(), ex),
                    _ => rep
                        .live_vars
                        .diff("gdb could not read the value".into(), ex),
                }
            }
        }
    }
}

#[test]
fn oracle_against_gdb() {
    if !have("gdb") || !have("gcc") {
        eprintln!("gdb or gcc missing: skipped");
        return;
    }
    // The gdb side needs Python with `Breakpoint.locations` (gdb 13 or later).
    let py = Command::new("gdb")
        .args([
            "-batch",
            "-nx",
            "-ex",
            "python import gdb; assert hasattr(gdb.Breakpoint, 'locations')",
        ])
        .output();
    if !py
        .map(|o| o.status.success() && o.stderr.is_empty())
        .unwrap_or(false)
    {
        eprintln!("gdb without Python or too old: skipped");
        return;
    }
    let reports: Vec<(String, Option<Report>)> = std::thread::scope(|s| {
        let hs: Vec<_> = CONFIGS
            .iter()
            .filter(|c| have(c.cc))
            .map(|c| (c.label.to_string(), s.spawn(move || run_config(c))))
            .collect();
        hs.into_iter()
            .map(|(l, h)| (l, h.join().unwrap()))
            .collect()
    });
    let mut all = Report::default();
    for (label, r) in reports {
        let Some(r) = r else { continue };
        eprintln!(
            "{label}: pcs {} scopes {}/{} stops {} frames {}/{} vars {}/{} loclists {}/{} lines {}/{} (raw {}/{}) funcs {}/{} rules {:?}",
            r.pcs,
            r.scopes.agree,
            r.scopes.total,
            r.stops,
            r.live_frames.agree,
            r.live_frames.total,
            r.live_vars.agree,
            r.live_vars.total,
            r.loclists.agree,
            r.loclists.total,
            r.lines.agree,
            r.lines.total,
            r.lines_raw.agree,
            r.lines_raw.total,
            r.funcs.agree,
            r.funcs.total,
            r.funcs_rule
        );
        all.pcs += r.pcs;
        all.stops += r.stops;
        all.scopes.merge(&label, r.scopes);
        all.live_frames.merge(&label, r.live_frames);
        all.live_vars.merge(&label, r.live_vars);
        all.loclists.merge(&label, r.loclists);
        all.lines.merge(&label, r.lines);
        all.lines_raw.merge(&label, r.lines_raw);
        all.funcs.merge(&label, r.funcs);
        for (k, n) in r.funcs_rule {
            *all.funcs_rule.entry(k).or_default() += n;
        }
    }
    all.scopes
        .print("scope chains at sampled pcs (names per scope)");
    all.live_frames.print("live stops: frames (names)");
    all.live_vars
        .print("live stops: optimized-out status per variable");
    all.loclists
        .print("selected location list entry vs llvm-dwarfdump");
    all.lines.print("line breakpoints, daemon composition");
    all.lines_raw.print("line breakpoints, raw line_addresses");
    all.funcs.print("function breakpoints");
    eprintln!("function breakpoint rules: {:?}", all.funcs_rule);
    assert!(all.scopes.total > 1000, "too few pcs compared");
    assert!(all.stops > 200, "too few live stops");
    assert!(all.lines.total > 900, "too few lines compared");
    // Every difference must be of a known, explained class.
    assert_eq!(
        all.scopes.agree, all.scopes.total,
        "scope chains differ from gdb"
    );
    assert_eq!(
        all.live_frames.agree, all.live_frames.total,
        "live frames differ from gdb"
    );
    only_classes(
        &all.live_vars,
        &[
            "gdb optimized out, ours an entry value (DW_OP_entry_value: needs the caller's call-site value)",
            "gdb optimized out, ours pieces (gdb calls a partly optimized-out value optimized out)",
        ],
    );
    only_classes(
        &all.loclists,
        &["llvm-dwarfdump printed no operations (GNU typed-stack ops)"],
    );
    only_classes(&all.lines, &[FILE_SWITCH]);
    only_classes(&all.funcs, &["gdb cannot break on the linkage name"]);
}

fn only_classes(t: &Tally, known: &[&str]) {
    for k in t.classes.keys() {
        assert!(
            known.contains(&k.as_str()),
            "unexplained difference class: {k}"
        );
    }
}
