//! Oracle against gdb.
//!
//! `tests/data/exprs.c`, `exprs.cc` and `conts.cc` (C++ standard-library
//! containers, smart pointers, optionals) are compiled with gcc and clang at
//! -O0 and -O2, DWARF 4 and 5, and run under gdb in batch mode
//! (`tests/data/gdbexpr.py`): at the call of `marker`, gdb goes up one
//! frame and prints every expression of the lists below (`output`), then
//! dumps the frame's registers (as gdb unwound them), its CFA and the
//! program's memory. Offline, each expression is compiled by ldb-cexpr
//! (identifiers answered from ldb-scope's variables at the frame's pc and a
//! name index of globals), evaluated (variables located with ldb-expr from
//! the dumped registers and memory, exactly as the shell does) and shown
//! (ldb-fmt, or `show::text`). Both texts are tokenized and compared
//! structurally: numbers by value (floats numerically), strings and names
//! exactly, after removing what is presentation only (pointer type
//! prefixes, `<symbol>` annotations, gdb's `{type}` before function
//! addresses). Every expression is counted in a class; differences are
//! printed. The test fails on a value difference or an error on one side
//! only that is not in `KNOWN`.
//!
//! For `conts.cc` gdb uses libstdc++'s xmethods (`v[i]` on vector, array
//! and deque, `*p`, `p->m`, `p[i]` on unique_ptr and shared_ptr), which
//! gdb loads with the pretty printers; what they lack (strings, spans,
//! optionals) is compared against gdb's reading of the raw members, and an
//! index out of range against gdb's `.at(i)` (whose xmethod checks the
//! bounds, so both sides fail). Errors gdb does not give (it reads past the
//! end, or has no xmethod) are checked on ldb's side (`CONT_ERRORS`).
//!
//! Skips with a message if gdb cannot run a process here or no compiler is
//! found.

#![allow(clippy::type_complexity)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::dwarf::*;
use ldb_cexpr::consts::*;
use ldb_cexpr::eval::{self, Value};
use ldb_cexpr::{compile, show, Error, Expr, Reply, Request, TypeRef};
use ldb_fmt::consts::WINDOW;
use ldb_fmt::Config;

const C_EXPRS: &[&str] = &[
    // integers and conversions
    "g_counter",
    "g_counter + 1",
    "g_counter * 3 - 7",
    "g_counter / 5",
    "g_counter % 5",
    "-g_counter",
    "~g_counter",
    "!g_counter",
    "g_big",
    "g_big / 1000",
    "g_big >> 3",
    "g_big < 0",
    "g_mask",
    "g_mask >> 4",
    "g_mask & 0xff",
    "g_mask | 1",
    "g_mask ^ g_counter",
    "g_mask + g_counter",
    "(int)g_mask",
    "(short)g_mask",
    "g_mask > g_big",
    "g_short",
    "g_short * 2",
    "(unsigned short)g_short",
    "g_short < 0u",
    "g_short < 0",
    "g_u64",
    "g_u64 + 1",
    "g_u64 >> 60",
    "(int)g_u64",
    "g_i8",
    "g_i8 - 1",
    "(unsigned char)g_i8",
    "g_ul",
    "g_ul * 3",
    "g_ul > 2147483647",
    "g_const + g_vol",
    "g_vol * g_vol",
    "g_yes",
    "g_yes + 1",
    "!g_yes",
    // literals
    "(char)65",
    "'a'",
    "'a' + 1",
    "'\\n'",
    "'\\377'",
    "0x7fffffff + 1",
    "2147483648",
    "4294967296",
    "0xffffffff",
    "-1u",
    "10 / 3",
    "-10 / 3",
    "10 % 3",
    "-10 % 3",
    "1 << 31",
    "1 << 30",
    "1L << 40",
    "sizeof(int)",
    "sizeof(long double)",
    "sizeof(struct item)",
    "sizeof(item_t *)",
    "sizeof(union num)",
    "sizeof g_bytes",
    "sizeof g_grid / sizeof g_grid[0]",
    // floats
    "g_ratio",
    "g_ratio == 0.1",
    "g_ratio > 0.1f",
    "g_ratio < 1",
    "(float)g_ratio",
    "(int)g_half",
    "g_half == 0.5",
    "-g_half",
    "g_ld",
    "g_ld > 3",
    "(double)g_ld",
    "g_neg",
    "(int)g_neg",
    "(unsigned char)g_neg",
    "g_neg < g_half",
    "1.5",
    "2.5f",
    "1e10",
    "0.1",
    "1e-5",
    "(double)g_counter",
    "(float)g_big",
    // arrays and strings
    "g_bytes",
    "g_bytes[3]",
    "g_bytes[3] + g_bytes[4]",
    "g_bytes[1]@3",
    "*g_bytes@2",
    "g_text",
    "g_text[4]",
    "*g_text",
    "&g_text[7]",
    "g_text + 7",
    "sizeof g_text",
    "g_msg",
    "*g_msg",
    "g_msg[2]",
    "g_msg + 1",
    "g_grid",
    "g_grid[1]",
    "g_grid[1][2]",
    "*g_grid[1]",
    "g_grid[0][1] + g_grid[1][0]",
    "&g_grid[1][1] - &g_grid[0][0]",
    "sizeof g_grid[0]",
    // structures, pointers
    "g_rect",
    "g_rect.lo",
    "g_rect.hi.y",
    "g_rect.label",
    "g_rect.label[1]",
    "&g_rect.hi",
    "(&g_rect)->lo.x",
    "g_head",
    "*g_head",
    "g_head->key",
    "g_head->next->key",
    "g_head->next->next->name",
    "g_head->next->next->next",
    "g_head->next->weight > 1",
    "g_head->next->weight",
    "g_nodes[1].name",
    "g_nodes[2].key",
    "&g_nodes[2] - &g_nodes[0]",
    "(g_head + 1)->key",
    "g_head[2].key",
    "*g_head->next",
    "g_head->name[0] == 'a'",
    "g_items[0]->name",
    "g_items[1] == 0",
    "*g_items@2",
    "g_nodes[0].next == &g_nodes[1]",
    "g_head->next - g_head",
    "(long)g_head->next - (long)g_head",
    // bit fields, anonymous members, unions
    "g_flags",
    "g_flags.ready",
    "g_flags.mode",
    "g_flags.delta",
    "g_flags.wide",
    "g_flags.mode + g_flags.delta",
    "g_flags.wide > 100000",
    "g_anon.tag",
    "g_anon.iv",
    "g_anon.fv",
    "g_anon.a",
    "g_anon.b",
    "g_anon",
    "g_num.i",
    "g_num.f",
    "g_num.b",
    "g_num.b[3]",
    // enumerations, function pointers
    "g_color",
    "g_color == BLUE",
    "g_color == 6",
    "g_color + 1",
    "(enum color)5",
    "g_sign",
    "g_sign < 0",
    "g_sign == NEG",
    "ZERO",
    "POS + 1",
    "BLUE - GREEN",
    "g_op == add",
    "g_op != 0",
    "g_bucket.vals",
    "g_bucket.vals[g_bucket.count]",
    "g_bucket.head == 0",
    "g_bucket.head->name",
    "g_bucket.vals[1]@2",
    "g_mat.cells[2][3]",
    "g_mat.cells[1]",
    "g_mat.rows * g_mat.cols",
    "g_pts[0].x",
    "g_pts[3].y",
    "g_pts[1]",
    "*g_pts@2",
    "(g_pts + 2)->x",
    "g_null",
    "g_null == 0",
    "!g_null",
    "g_null + 1",
    "*g_null",
    // casts and addresses
    "&g_counter",
    "*&g_counter",
    "(struct item *)g_head == g_head",
    "((struct item *)g_nodes)->key",
    "*(int *)&g_mask",
    "*(unsigned char *)&g_counter",
    "(char *)g_text",
    "(long)&g_nodes[1] - (long)&g_nodes[0]",
    "(item_t *)&g_nodes[2]",
    "((item_t *)&g_nodes[2])->name",
    // logic
    "g_counter > 40 && g_mask != 0",
    "g_counter < 40 || g_null",
    "g_counter < 40 || !g_null",
    "g_counter ? 1 : 2",
    "g_null ? g_counter : -1",
    "g_counter > 0 ? g_ratio : 0",
    // registers
    "$rsp == $sp",
    "$pc == $rip",
    "$sp != 0",
    "$rbp != 0",
    // locals of walk
    "sum",
    "i",
    "limit",
    "it",
    "r",
    "r->lo",
    "r->hi.x",
    "r->label",
    "*r",
    "local",
    "local.x",
    "local.y + 1",
    "arr",
    "arr[2]",
    "arr[1]@3",
    "*arr@5",
    "sum + local.x + arr[2]",
    "&local == &local",
    "sizeof arr",
    "sizeof local",
    "&arr[4] - arr",
    // errors
    "nosuch",
    "g_head->nosuch",
    "g_counter.x",
    "*g_counter",
    "1 / 0",
    "&1",
];

const CXX_EXPRS: &[&str] = &[
    "this->lo.x",
    "lo.x",
    "hi.y - lo.y",
    "hi",
    "id",
    "this->id",
    "ref",
    "ref + 1",
    "this->ref",
    "filled",
    "!filled",
    "*this",
    "this->lo",
    "w",
    "h",
    "w * h",
    "geo::g_scale",
    "geo::g_scale * w",
    "geo::Shape::count",
    "geo::g_color",
    "geo::g_color == geo::Color::Blue",
    "geo::g_color == geo::Color::Red",
    "(int)geo::Color::Green",
    "g_value",
    "g_ref",
    "g_ref + 1",
    "g_points[1].y",
    "g_points",
    "g_points[2]",
    "&g_points[1]",
    "g_multi.b1",
    "g_multi.b2",
    "g_multi.w",
    "g_multi.m",
    "g_multi.flag",
    "g_multi",
    "g_u8",
    "g_u8 + 1",
    "g_on",
    "!g_on",
    "g_on == true",
    "g_value > 5",
    "g_value == 3",
    "g_name",
    "g_name[1]",
    "g_big",
    "g_big >> 20",
    "sizeof(geo::Point)",
    "sizeof(Multi)",
    "static_cast<int>(g_u8) * 2",
    "(geo::Point *)g_points",
    "((geo::Point *)g_points)[2].x",
    "reinterpret_cast<geo::Point *>(&g_points[1])->x",
    "nullptr",
    "true",
    "true + 1",
    "1 < 2",
    "'x'",
    "nosuch",
];

/// C++ standard-library objects (`conts.cc`, stopped in `Box::use`): (ldb's
/// expression, gdb's, or "" for the same). See the module documentation.
const CONT_EXPRS: &[(&str, &str)] = &[
    // std::vector
    ("g_vi[0]", ""),
    ("g_vi[4]", ""),
    ("g_vi[1] + g_vi[2]", ""),
    ("g_vi[g_i]", ""),
    ("g_vi[g_vi[0] / 10]", ""),
    ("*&g_vi[3]", ""),
    ("&g_vi[1]", ""),
    ("&g_vi[3] - &g_vi[1]", ""),
    ("sizeof g_vi[0]", ""),
    ("g_vi[1]@3", ""),
    ("g_vi[0]@5", ""),
    ("g_vi[5]", "g_vi.at(5)"),
    ("g_vi[2]@4", "g_vi.at(5)"),
    ("g_vempty[0]", "g_vempty.at(0)"),
    ("g_vp[1]", ""),
    ("g_vp[1].a", ""),
    ("g_vp[2].b", ""),
    ("&g_vp[1]", ""),
    ("(&g_vp[0])->b", ""),
    ("g_vp[0]@2", ""),
    ("g_vv[0]", ""),
    ("g_vv[1]", ""),
    ("g_vv[2][1]", ""),
    ("g_vv[1][0]", "g_vv[1].at(0)"),
    ("g_vs[1]", ""),
    ("g_vs[2]", ""),
    ("g_vs[1][1]", "g_vs[1]._M_dataplus._M_p[1]"),
    ("g_vd[1]", ""),
    ("g_vd[0] > 1", ""),
    ("g_vq[0].v[1]", ""),
    ("g_vq[1].p.b", ""),
    ("g_vq[1].v", ""),
    // std::vector<bool>
    ("g_vb[0]", ""),
    ("g_vb[1]", ""),
    ("g_vb[3]", ""),
    ("g_vb[9]", ""),
    ("g_vb[1] == g_vb[2]", ""),
    ("g_vb[10]", "g_vb.at(10)"),
    // strings
    ("g_s[1]", "g_s._M_dataplus._M_p[1]"),
    ("&g_s[1]", "&g_s._M_dataplus._M_p[1]"),
    ("g_s[1]@3", "g_s._M_dataplus._M_p[1]@3"),
    ("g_slong[10]", "g_slong._M_dataplus._M_p[10]"),
    ("g_sv[2]", "g_sv._M_str[2]"),
    // std::array, std::span
    ("g_ai[3]", ""),
    ("g_ai[0] + g_ai[1]", ""),
    ("g_ai[1]@2", ""),
    ("&g_ai[2]", ""),
    ("g_ai[4]", "g_ai.at(4)"),
    ("g_ap[1]", ""),
    ("g_ap[1].b", ""),
    ("g_a0[0]", "g_a0.at(0)"),
    ("g_spn[2]", "g_spn._M_ptr[2]"),
    ("g_spn[0]@5", "g_spn._M_ptr[0]@5"),
    ("g_spn3[1]", "g_spn3._M_ptr[1]"),
    // std::deque (300 ints over three buffers)
    ("g_dq[0]", ""),
    ("g_dq[127]", ""),
    ("g_dq[128]", ""),
    ("g_dq[299]", ""),
    ("&g_dq[200]", ""),
    ("g_dq[300]", "g_dq.at(300)"),
    ("g_dqp[1].b", ""),
    // smart pointers
    ("*g_up", ""),
    ("g_up->a", ""),
    ("g_up->b", ""),
    ("(*g_up).a + 1", ""),
    ("&*g_up", ""),
    ("*g_upnull", ""),
    ("g_uarr[1]", ""),
    ("(*g_upv)[1]", ""),
    ("*g_shp", ""),
    ("g_shp->a", ""),
    ("g_shp->b == 's'", ""),
    ("*g_shnull", ""),
    ("*g_wp", ""),
    ("g_vup[0]->a", ""),
    ("*g_vup[0]", ""),
    ("g_vup[1]->a", ""),
    // std::optional
    ("*g_op", "g_op._M_payload._M_payload._M_value"),
    ("g_op->a", "g_op._M_payload._M_payload._M_value.a"),
    ("*g_oi + 1", "g_oi._M_payload._M_payload._M_value + 1"),
    // no lookup by key, no index on node containers
    ("g_m[1]", ""),
    ("g_l[0]", ""),
    ("g_set[0]", ""),
    // the frame's variables: a `const std::vector<int> &`, a `std::deque &`,
    // members of `*this`
    ("v[1]", ""),
    ("v[0]@3", ""),
    ("d[2]", ""),
    ("d[i]", ""),
    ("items[2]", ""),
    ("this->items[4]", ""),
    ("items[i] + v[i]", ""),
    ("owned->a", ""),
    ("*owned", ""),
    ("items[5]", "items.at(5)"),
];

/// Errors gdb does not give (it reads past the end, or has no xmethod), on
/// ldb's side only: (expression, ldb's `Kind: message`, up to its length).
const CONT_ERRORS: &[(&str, &str)] = &[
    (
        "g_vi[-1]",
        "IndexNegative: index -1 out of range: std::vector of length 5",
    ),
    (
        "g_vi[1]@5",
        "IndexRange: index 5 out of range: std::vector of length 5",
    ),
    (
        "g_s[5]",
        "IndexRange: index 5 out of range: std::string of length 5",
    ),
    (
        "g_sv[9]",
        "IndexRange: index 9 out of range: std::string_view of length 9",
    ),
    (
        "g_spn[5]",
        "IndexRange: index 5 out of range: std::span of length 5",
    ),
    (
        "g_spn3[3]",
        "IndexRange: index 3 out of range: std::span of length 3",
    ),
    (
        "*g_onone",
        "NoValue: the std::optional has no value (disengaged)",
    ),
    ("*g_upnull", "NoValue: the std::unique_ptr is null"),
    ("g_dq[1]@2", "CxxUnsupported: x@n needs contiguous elements"),
    (
        "g_m[1]",
        "CxxUnsupported: std::map: lookup by key is not supported",
    ),
    (
        "*g_wp",
        "CxxUnsupported: a std::weak_ptr cannot be dereferenced",
    ),
    ("g_vi.size()", "MethodCall: method calls are not supported"),
];

/// Known, explained differences: (substring of the variant, expression,
/// reason). They are counted but do not fail the test.
const KNOWN: &[(&str, &str, &str)] = &[
    // gdb 18 has no `nullptr` keyword; ldb-cexpr has.
    ("exprs.cc", "nullptr", "gdb lacks nullptr"),
    // ldb-fmt by design: base class names as the DIE spells them, references
    // inside aggregates followed, enumerators of `enum class` unqualified.
    (
        "exprs.cc",
        "*this",
        "ldb-fmt shows <Shape> and follows the reference member",
    ),
    (
        "exprs.cc",
        "geo::g_color",
        "ldb-fmt shows enum class enumerators unqualified",
    ),
    // gdb recovers these parameters from call-site entry values
    // (DW_OP_entry_value); the shell does not use call sites yet (cli.md).
    ("-O2", "limit", "entry value"),
    ("-O2", "r", "entry value"),
    ("-O2", "r->lo", "entry value"),
    ("-O2", "r->hi.x", "entry value"),
    ("-O2", "r->label", "entry value"),
    ("-O2", "*r", "entry value"),
];

// ---------------------------------------------------------------------------
// Building and running

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn tmp() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-cexpr-oracle");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn compile_prog(cc: &str, src: &Path, opt: &str, dwarf: u32, out: &Path) -> bool {
    // std::span needs C++20 (clang's default is C++17).
    let std: &[&str] = if src.ends_with("conts.cc") {
        &["-std=c++20"]
    } else {
        &[]
    };
    let r = Command::new(cc)
        .args([
            opt,
            "-g",
            &format!("-gdwarf-{dwarf}"),
            "-no-pie",
            "-fno-eliminate-unused-debug-types",
            "-o",
        ])
        .arg(out)
        .args(std)
        .arg(src)
        .output();
    match r {
        Ok(o) if o.status.success() => true,
        Ok(o) => {
            // clang does not know -fno-eliminate-unused-debug-types.
            let r2 = Command::new(cc)
                .args([opt, "-g", &format!("-gdwarf-{dwarf}"), "-no-pie", "-o"])
                .arg(out)
                .args(std)
                .arg(src)
                .output();
            match r2 {
                Ok(o2) if o2.status.success() => true,
                _ => {
                    eprintln!("{cc} failed: {}", String::from_utf8_lossy(&o.stderr));
                    false
                }
            }
        }
        Err(_) => false,
    }
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn unescape(s: &str) -> String {
    let mut r = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => r.push('\n'),
                Some(x) => r.push(x),
                None => {}
            }
        } else {
            r.push(c);
        }
    }
    r
}

fn run_gdb(exe: &Path, exprs: &[&str]) -> Option<Dump> {
    let name = exe.file_name().unwrap().to_string_lossy().into_owned();
    let out = tmp().join(format!("{name}.dump"));
    let list = tmp().join(format!("{name}.exprs"));
    std::fs::write(&list, exprs.join("\n") + "\n").unwrap();
    let _ = std::fs::remove_file(&out);
    let r = Command::new("gdb")
        .args(["-batch", "-nx", "-x"])
        .arg(data("gdbexpr.py"))
        .arg(exe)
        .env("LDB_CEXPR_OUT", &out)
        .env("LDB_CEXPR_EXPRS", &list)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .output()
        .ok()?;
    let text = match std::fs::read_to_string(&out) {
        Ok(t) => t,
        Err(_) => {
            eprintln!(
                "gdb produced no dump: {}",
                String::from_utf8_lossy(&r.stderr)
            );
            return None;
        }
    };
    let mut d = Dump::default();
    for line in text.lines() {
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        match kind {
            "ok" => d.results.push(Ok(unescape(rest))),
            "err" => d.results.push(Err(unescape(rest))),
            "pc" => d.pc = u64::from_str_radix(rest, 16).unwrap(),
            "cfa" => d.cfa = u64::from_str_radix(rest.trim_start_matches("0x"), 16).ok(),
            "reg" => {
                let (n, v) = rest.split_once(' ').unwrap();
                if v != "-" {
                    d.regs
                        .insert(n.parse().unwrap(), u64::from_str_radix(v, 16).unwrap());
                }
            }
            "region" => {
                let (a, h) = rest.split_once(' ').unwrap();
                d.regions
                    .push((u64::from_str_radix(a, 16).unwrap(), unhex(h)));
            }
            _ => {}
        }
    }
    if d.results.len() != exprs.len() {
        eprintln!(
            "gdb answered {} of {} expressions",
            d.results.len(),
            exprs.len()
        );
        return None;
    }
    Some(d)
}

// ---------------------------------------------------------------------------
// ldb-cexpr, answered from the program and the dump

struct Env<'a> {
    p: &'a Prog,
    f: Frame,
    d: &'a Dump,
    lang: u8,
}

impl Env<'_> {
    fn compile(&self, text: &str) -> Result<Expr, Error> {
        let mut c = compile::Compiler::new(text.as_bytes(), self.lang)?;
        let mut cur = self.f.unit;
        let mut reply = Reply::None;
        for _ in 0..1_000_000 {
            let ctx = self.p.ctx(cur);
            match compile::step(ctx, &mut c, reply)? {
                compile::Outcome::Done => return Ok(c.expr),
                compile::Outcome::Continue => reply = Reply::None,
                compile::Outcome::Need(r) => {
                    reply = match r {
                        Request::Ident { id } => {
                            let n = String::from_utf8_lossy(c.expr.ident(id as usize)).into_owned();
                            ident(self.p, &self.f, self.d, &n)
                        }
                        Request::Type { id } => {
                            let (tag, n) = c.expr.type_name(id as usize);
                            let n = String::from_utf8_lossy(n).into_owned();
                            match self.p.type_named(tag, &n) {
                                Some(e) => Reply::Type(TypeRef::Info(e.die)),
                                None => Reply::NotFound,
                            }
                        }
                        Request::Complete { decl } => {
                            let TypeRef::Info(o) = decl else {
                                panic!("{decl:?}")
                            };
                            match self.p.complete(o) {
                                Some(e) => Reply::Type(TypeRef::Info(e.die)),
                                None => Reply::NotFound,
                            }
                        }
                        Request::Unit { offset, .. } => {
                            self.switch(&mut cur, self.p.unit_at(offset))
                        }
                        Request::UnitOf { die, .. } => self.switch(&mut cur, self.p.unit_of(die)),
                        _ => Reply::Unavailable,
                    };
                }
            }
        }
        panic!("compile of {text} did not finish")
    }

    fn switch(&self, cur: &mut usize, to: Option<usize>) -> Reply {
        match to {
            Some(u) => {
                *cur = u;
                Reply::Unit
            }
            None => Reply::Unavailable,
        }
    }

    fn eval(&self, e: &Expr) -> Result<Value, Error> {
        let mut st = eval::start(e);
        let mut reply = Reply::None;
        for _ in 0..100_000 {
            match eval::step(e, &mut st, reply)? {
                eval::Outcome::Done(v) => return Ok(v),
                eval::Outcome::Continue => reply = Reply::None,
                eval::Outcome::Need(r) => {
                    reply = match r {
                        Request::Ident { id } => {
                            let n = String::from_utf8_lossy(e.ident(id as usize)).into_owned();
                            ident(self.p, &self.f, self.d, &n)
                        }
                        Request::Memory { addr, size } => {
                            let b = self.d.read(addr, size as usize);
                            if b.is_empty() {
                                Reply::Unavailable
                            } else {
                                let mut data = [0u8; MAX_READ];
                                data[..b.len()].copy_from_slice(&b);
                                Reply::Memory {
                                    data,
                                    len: b.len() as u8,
                                }
                            }
                        }
                        Request::Register { reg } => match self.d.regs.get(&reg) {
                            Some(v) => Reply::Register(*v),
                            None => Reply::Unavailable,
                        },
                        _ => Reply::Unavailable,
                    };
                }
            }
        }
        panic!("eval did not finish")
    }

    fn render(&self, root: ldb_fmt::Root, direct: &[u8]) -> String {
        let mut cfg = Config::DEFAULT;
        cfg.pointer_types = ldb_fmt::consts::PT_TOP;
        cfg.follow_char_ptr = true;
        cfg.c_tags = self.lang == LANG_C;
        cfg.max_elements = 200;
        cfg.max_string = 200;
        cfg.max_depth = 8;
        let mut out = vec![0u8; 8192];
        let mut cur = self.f.unit;
        let mut st =
            ldb_fmt::start(self.p.ctx_direct(cur, direct), root, cfg, 8000, out.len()).unwrap();
        let mut reply = ldb_fmt::Reply::None;
        for _ in 0..1_000_000 {
            let ctx = self.p.ctx_direct(cur, direct);
            match ldb_fmt::step(ctx, st, reply, &mut out).unwrap() {
                ldb_fmt::Outcome::Continue(s) => {
                    st = s;
                    reply = ldb_fmt::Reply::None;
                }
                ldb_fmt::Outcome::Need(s, r) => {
                    st = s;
                    reply = match r {
                        ldb_fmt::Request::Memory { addr, size } => {
                            let b = self.d.read(addr, (size as usize).min(WINDOW));
                            if b.is_empty() {
                                ldb_fmt::Reply::Unavailable
                            } else {
                                let mut data = [0u8; WINDOW];
                                data[..b.len()].copy_from_slice(&b);
                                ldb_fmt::Reply::Memory {
                                    data,
                                    len: b.len() as u32,
                                }
                            }
                        }
                        ldb_fmt::Request::Unit { offset, .. } => match self.p.unit_at(offset) {
                            Some(u) => {
                                cur = u;
                                ldb_fmt::Reply::Unit
                            }
                            None => ldb_fmt::Reply::Unavailable,
                        },
                        ldb_fmt::Request::UnitOf { die, .. } => match self.p.unit_of(die) {
                            Some(u) => {
                                cur = u;
                                ldb_fmt::Reply::Unit
                            }
                            None => ldb_fmt::Reply::Unavailable,
                        },
                        ldb_fmt::Request::Signature { .. } => ldb_fmt::Reply::Unavailable,
                    };
                }
                ldb_fmt::Outcome::Done(s) => {
                    return String::from_utf8(out[..s.len].to_vec()).unwrap()
                }
            }
        }
        panic!("render did not finish")
    }

    /// `print`: the text, or the error message.
    fn print(&self, text: &str) -> Result<String, String> {
        let r = self.compile(text).and_then(|e| {
            let v = self.eval(&e)?;
            Ok((e, v))
        });
        let (e, v) = match r {
            Ok(x) => x,
            Err(err) => return Err(message(text, err)),
        };
        match show::plan(&e, &v) {
            Ok(show::Show::Fmt(root)) => Ok(self.render(root, v.bytes())),
            Ok(show::Show::Text) => {
                let mut buf = [0u8; 512];
                let n = show::text(&e, &v, &mut buf);
                Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
            }
            Ok(show::Show::TextCstr(root)) => {
                let mut buf = [0u8; 512];
                let n = show::text(&e, &v, &mut buf);
                Ok(format!(
                    "{} {}",
                    String::from_utf8_lossy(&buf[..n]),
                    self.render(root, &[])
                ))
            }
            Err(err) => Err(message(text, err)),
        }
    }
}

fn message(text: &str, err: Error) -> String {
    let mut buf = [0u8; 512];
    let n = show::message(text.as_bytes(), err, &mut buf);
    format!("{:?}: {}", err.kind, String::from_utf8_lossy(&buf[..n]))
}

// ---------------------------------------------------------------------------
// Comparison

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Int(i128),
    Float(f64),
    Str(String),
    Word(String),
    Punct(char),
}

/// Removes presentation-only parts: `(type) ` before an address, ` <sym>`
/// after one, gdb's `{type} ` before a function address, and the trailing
/// NULs of character arrays gdb shows and ldb-fmt drops by design.
fn normalize(s: &str) -> String {
    let s = &s.replace("\\000\"", "\"");
    let mut s = s.clone();
    while s.contains("\\000\"") {
        s = s.replace("\\000\"", "\"");
    }
    let b: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        // `(...)` or `{...}` (balanced) directly followed by ` 0x`.
        if b[i] == '(' || b[i] == '{' {
            let (open, close) = if b[i] == '(' { ('(', ')') } else { ('{', '}') };
            let mut depth = 0;
            let mut j = i;
            while j < b.len() {
                if b[j] == open {
                    depth += 1;
                } else if b[j] == close {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                } else if b[j] == '"' || b[j] == '=' {
                    break;
                }
                j += 1;
            }
            if j < b.len()
                && depth == 0
                && b[j..]
                    .iter()
                    .collect::<String>()
                    .starts_with(&format!("{close} 0x"))
            {
                i = j + 2;
                continue;
            }
        }
        // ` <symbol+off>` after an address.
        if b[i] == ' ' && i + 1 < b.len() && b[i + 1] == '<' && out.contains("0x") {
            let rest: String = b[i + 1..].iter().collect();
            if let Some(end) = rest.find('>') {
                let inner = &rest[1..end];
                if !inner.starts_with("repeats") && !inner.starts_with("unreadable") {
                    i += end + 2;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn tokens(s: &str) -> Vec<Tok> {
    let b: Vec<char> = s.chars().collect();
    let mut v = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < b.len() && b[j] != c {
                if b[j] == '\\' {
                    j += 1;
                }
                j += 1;
            }
            v.push(Tok::Str(b[i..(j + 1).min(b.len())].iter().collect()));
            i = j + 1;
        } else if c.is_ascii_digit() || (c == '-' && i + 1 < b.len() && b[i + 1].is_ascii_digit()) {
            let mut j = i + 1;
            while j < b.len()
                && (b[j].is_ascii_alphanumeric()
                    || b[j] == '.'
                    || ((b[j] == '+' || b[j] == '-') && (b[j - 1] == 'e')))
            {
                j += 1;
            }
            let t: String = b[i..j].iter().collect();
            let tok = if let Some(h) = t.strip_prefix("0x") {
                Tok::Int(i128::from_str_radix(h, 16).unwrap_or(-1))
            } else if t.contains('.') || t.contains('e') || t.contains("inf") || t.contains("nan") {
                Tok::Float(t.parse().unwrap_or(f64::NAN))
            } else {
                match t.parse::<i128>() {
                    Ok(x) => Tok::Int(x),
                    Err(_) => Tok::Word(t),
                }
            };
            v.push(tok);
            i = j;
        } else if c.is_alphanumeric() || c == '_' {
            let mut j = i;
            while j < b.len() && (b[j].is_alphanumeric() || b[j] == '_' || b[j] == ':') {
                j += 1;
            }
            v.push(Tok::Word(b[i..j].iter().collect()));
            i = j;
        } else {
            v.push(Tok::Punct(c));
            i += 1;
        }
    }
    v
}

fn same_tokens(a: &[Tok], b: &[Tok]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| match (x, y) {
            // A float shown with more digits by gdb (`%g` with 9 or 17
            // digits) and the shortest text by ldb-fmt: the same value of
            // its type.
            (Tok::Float(p), Tok::Float(q)) => {
                p == q
                    || (p.is_nan() && q.is_nan())
                    || (*p as f32 == *q as f32 && (*p as f32).is_finite())
            }
            (Tok::Float(p), Tok::Int(q)) | (Tok::Int(q), Tok::Float(p)) => {
                *p == *q as f64 || (*p as f32 == *q as f32 && (*p as f32).is_finite())
            }
            _ => x == y,
        })
}

fn classify(gdb: &Result<String, String>, mine: &Result<String, String>) -> &'static str {
    match (gdb, mine) {
        (Ok(g), Ok(m)) => {
            if g == m {
                "same text"
            } else if normalize(g) == normalize(m) {
                "same after removing type prefixes/symbols"
            } else if same_tokens(&tokens(&normalize(g)), &tokens(&normalize(m))) {
                "same value, other number text"
            } else {
                "DIFFERENT VALUE"
            }
        }
        (Err(_), Err(_)) => "error on both sides",
        (Ok(g), Err(m)) if g.contains("<optimized out>") && m.starts_with("OptimizedOut") => {
            "optimized out on both sides"
        }
        (Err(_), Ok(_)) => "ERROR IN GDB ONLY",
        (Ok(_), Err(_)) => "ERROR IN LDB ONLY",
    }
}

fn is_failure(class: &str) -> bool {
    class.chars().any(|c| c.is_ascii_uppercase())
        && class.chars().filter(|c| c.is_ascii_uppercase()).count() > 3
}

#[test]
fn oracle() {
    if Command::new("gdb").arg("--version").output().is_err() {
        eprintln!("SKIP: no gdb");
        return;
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut failures = Vec::new();
    let mut known = Vec::new();
    let mut variants = 0;
    let mut total = 0;
    let same = |l: &'static [&'static str]| -> Vec<(&'static str, &'static str)> {
        l.iter().map(|e| (*e, *e)).collect()
    };
    let conts: Vec<(&str, &str)> = CONT_EXPRS
        .iter()
        .map(|(e, g)| (*e, if g.is_empty() { *e } else { *g }))
        .collect();
    // The 24 variants (source, compiler, optimisation, DWARF version) are independent:
    // each compiles its own executable and runs its own gdb, so they run at once, one
    // thread each; the results are merged in the fixed variant order.
    let sources = [
        ("exprs.c", same(C_EXPRS), LANG_C, ["gcc", "clang"]),
        ("exprs.cc", same(CXX_EXPRS), LANG_CXX, ["g++", "clang++"]),
        ("conts.cc", conts, LANG_CXX, ["g++", "clang++"]),
    ];
    let mut jobs = Vec::new();
    for (src, pairs, lang, ccs) in &sources {
        for cc in ccs {
            for opt in ["-O0", "-O2"] {
                for dwarf in [4, 5] {
                    jobs.push((*src, pairs, *lang, *cc, opt, dwarf));
                }
            }
        }
    }
    struct Outcome {
        ran: bool,
        total: usize,
        counts: BTreeMap<String, usize>,
        failures: Vec<String>,
        known: Vec<String>,
    }
    let run_variant = |(src, pairs, lang, cc, opt, dwarf): &(&str, &Vec<(&'static str, &'static str)>, u8, &str, &str, u32)| -> Outcome {
        let mut o = Outcome { ran: false, total: 0, counts: BTreeMap::new(), failures: Vec::new(), known: Vec::new() };
        let (src, lang, cc, opt, dwarf) = (*src, *lang, *cc, *opt, *dwarf);
        let gdb_exprs: Vec<&str> = pairs.iter().map(|p| p.1).collect();
        let variant = format!("{src} {cc} {opt} dwarf{dwarf}");
        let exe = tmp().join(format!("{}-{cc}{opt}-d{dwarf}", src.replace('.', "_")));
        if !compile_prog(cc, &data(src), opt, dwarf, &exe) {
            eprintln!("SKIP {variant}: no compiler");
            return o;
        }
        let Some(d) = run_gdb(&exe, &gdb_exprs) else {
            eprintln!("SKIP {variant}: gdb could not run it");
            return o;
        };
        let p = Prog::load(&exe);
        let Some(f) = frame_at(&p, d.pc - 1) else {
            o.failures.push(format!("{variant}: no scope at {:#x}", d.pc));
            return o;
        };
        o.ran = true;
        let env = Env {
            p: &p,
            f,
            d: &d,
            lang,
        };
        if src == "conts.cc" {
            for (e, want) in CONT_ERRORS {
                o.total += 1;
                match env.print(e) {
                    Err(m) if m.starts_with(want) => {
                        *o.counts
                            .entry("error on ldb's side, as expected".into())
                            .or_default() += 1;
                    }
                    other => o.failures.push(format!(
                        "{variant}: {e}\n    ldb: {other:?}\n    want: {want}"
                    )),
                }
            }
        }
        for (k, (e, ge)) in pairs.iter().enumerate() {
            let mine = env.print(e);
            let gdb_text = if ge == e {
                String::new()
            } else {
                format!(" (gdb: {ge})")
            };
            let gdb = &d.results[k];
            let class = classify(gdb, &mine);
            o.total += 1;
            *o.counts.entry(class.to_string()).or_default() += 1;
            if class != "same text" {
                let line = format!("{variant}: {e}{gdb_text}\n    gdb: {gdb:?}\n    ldb: {mine:?}\n    -> {class}");
                let is_known =
                    KNOWN.iter().any(|(v, x, _)| variant.contains(v) && x == e);
                if is_failure(class) && !is_known {
                    o.failures.push(line);
                } else {
                    o.known.push(line);
                }
            }
        }
        o
    };
    let outcomes: Vec<Outcome> = std::thread::scope(|sc| {
        let hs: Vec<_> = jobs.iter().map(|j| sc.spawn(move || run_variant(j))).collect();
        hs.into_iter()
            .map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    for o in outcomes {
        variants += o.ran as usize;
        total += o.total;
        for (c, n) in o.counts {
            *counts.entry(c).or_default() += n;
        }
        failures.extend(o.failures);
        known.extend(o.known);
    }
    eprintln!("oracle: {variants} variants, {total} expressions");
    for (c, n) in &counts {
        eprintln!("  {n:5}  {c}");
    }
    for k in &known {
        eprintln!("{k}");
    }
    if variants == 0 {
        eprintln!("SKIP: nothing could run");
        return;
    }
    assert!(
        failures.is_empty(),
        "{} differences:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
