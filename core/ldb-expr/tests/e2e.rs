//! End-to-end evaluation oracle against gdb.
//!
//! `tests/data/exprs.c` is compiled with gcc and clang at -O0 and -O2, DWARF
//! 4 and 5, and run under gdb in batch mode (`tests/data/gdbdump.py`). At
//! each call of `marker`, gdb records the tested function's frame and its
//! caller's (pc, CFA, registers), the stack memory, and for every argument
//! and local: its address if in memory and the bytes of its value, or that
//! it is optimised out.
//!
//! Then, offline, this test finds each variable's DWARF location (exprloc or
//! the location-list entry for the frame's pc - 1, as gdb does for caller
//! frames), evaluates it with `ldb_expr`, and answers every request from the
//! dump: registers, CFA, stack memory, `.debug_addr`, base types, the frame
//! base (by evaluating `DW_AT_frame_base` the same way), and entry values
//! (by finding the caller's call site for the return address and
//! evaluating its `DW_AT_call_value` in the caller's frame). The resulting
//! location must have gdb's address, and the bytes it designates (memory,
//! register, stack value, implicit value, or assembled pieces) must equal
//! gdb's bytes; where gdb says optimised out, the evaluation must give no
//! complete value.
//!
//! Skips with a message if gdb cannot run a process here, or a compiler is
//! missing.

#![allow(non_upper_case_globals)]

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use common::dwarf::{load, ADie, Dwarf, Sects};
use ldb_dwarf::consts::*;
use ldb_expr::{step, Encoding, Error, Finished, Location, Outcome, Piece, Reply, Request, State};

const DW_TAG_GNU_call_site: u64 = 0x4109;
const DW_TAG_GNU_call_site_parameter: u64 = 0x410a;
const DW_AT_GNU_call_site_value: u64 = 0x2111;

// ---------------------------------------------------------------------------
// gdb's dump

#[derive(Debug, Clone, Default)]
struct Frame {
    pc: u64,
    cfa: u64,
    name: String,
    regs: Vec<Option<u64>>,
}

#[derive(Debug, Clone, PartialEq)]
enum GdbValue {
    Bytes(Vec<u8>),
    OptimizedOut,
    Error,
}

#[derive(Debug, Clone)]
struct Var {
    name: String,
    size: usize,
    addr: Option<u64>,
    value: GdbValue,
}

#[derive(Debug, Clone, Default)]
struct Hit {
    id: u32,
    frames: Vec<Frame>,
    vars: Vec<Var>,
    mem_lo: u64,
    mem: Vec<u8>,
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn parse_dump(text: &str) -> (u64, Vec<Hit>) {
    let mut main = 0;
    let mut hits = Vec::new();
    let mut cur = Hit::default();
    for line in text.lines() {
        let w: Vec<&str> = line.split(' ').collect();
        match w[0] {
            "main" => main = u64::from_str_radix(w[1], 16).unwrap(),
            "hit" => {
                cur = Hit {
                    id: w[1].parse().unwrap(),
                    ..Default::default()
                }
            }
            "frame" => cur.frames.push(Frame {
                pc: u64::from_str_radix(w[2], 16).unwrap(),
                cfa: u64::from_str_radix(w[3], 16).unwrap(),
                name: w[4].to_string(),
                regs: Vec::new(),
            }),
            "regs" => {
                cur.frames.last_mut().unwrap().regs = w[1..]
                    .iter()
                    .map(|r| {
                        if *r == "-" {
                            None
                        } else {
                            Some(u64::from_str_radix(r, 16).unwrap())
                        }
                    })
                    .collect()
            }
            "var" => cur.vars.push(Var {
                name: w[1].to_string(),
                size: w[2].parse().unwrap(),
                addr: if w[3] == "-" {
                    None
                } else {
                    Some(u64::from_str_radix(w[3], 16).unwrap())
                },
                value: match w[4] {
                    "opt" => GdbValue::OptimizedOut,
                    "err" => GdbValue::Error,
                    h => GdbValue::Bytes(unhex(h)),
                },
            }),
            "mem" => {
                cur.mem_lo = u64::from_str_radix(w[1], 16).unwrap();
                cur.mem = unhex(w[2]);
            }
            "end" => hits.push(std::mem::take(&mut cur)),
            _ => {}
        }
    }
    (main, hits)
}

// ---------------------------------------------------------------------------
// Answering requests from the dump

struct Ctx<'a> {
    dw: &'a Dwarf,
    sects: &'a Sects,
    hit: &'a Hit,
    bias: u64,
    /// Nesting of frame-base and entry-value evaluations.
    nest: u32,
}

/// What one evaluation produced.
struct Eval {
    finished: Finished,
    pieces: Vec<Piece>,
    expr: Vec<u8>,
    requests: Vec<Request>,
}

impl<'a> Ctx<'a> {
    fn mem(&self, addr: u64, size: usize) -> Option<Vec<u8>> {
        let off = addr.checked_sub(self.hit.mem_lo)? as usize;
        self.hit
            .mem
            .get(off..off.checked_add(size)?)
            .map(|s| s.to_vec())
    }

    fn reg(&self, frame: usize, r: u64) -> Option<u64> {
        *self.hit.frames[frame].regs.get(r as usize)?
    }

    /// The innermost concrete subprogram entry containing `pc` (DWARF
    /// address).
    fn function_at(&self, pc: u64) -> Option<usize> {
        self.dw.dies.iter().position(|d| {
            d.tag == DW_TAG_subprogram
                && self
                    .dw
                    .pc_range(d)
                    .is_some_and(|(lo, hi)| lo <= pc && pc < hi)
        })
    }

    /// The pc used to look up locations in a frame: pc - 1 in a caller
    /// frame, as a DWARF address.
    fn lookup_pc(&self, frame: usize) -> u64 {
        self.hit.frames[frame].pc - 1 - self.bias
    }

    /// The expression of a location attribute at the frame's pc. `None` if
    /// the attribute is absent or no list entry covers the pc.
    fn expr_of(&self, d: &ADie, name: u64, frame: usize) -> Option<Vec<u8>> {
        let a = d.attr(name)?;
        if let Some(e) = &a.expr {
            return Some(e.clone());
        }
        let pc = self.lookup_pc(frame);
        let list = a.list.as_ref()?;
        list.iter()
            .find(|e| !e.is_default && e.begin <= pc && pc < e.end)
            .or_else(|| list.iter().find(|e| e.is_default))
            .map(|e| e.expr.clone())
    }

    fn eval(
        &self,
        frame: usize,
        func: usize,
        expr: &[u8],
        enc: Encoding,
        value_mode: bool,
    ) -> Result<Eval, Error> {
        let st = if value_mode {
            State::value(enc, self.bias)?
        } else {
            State::location(enc, self.bias)?
        };
        let mut st = st;
        let mut reply = Reply::None;
        let mut pieces = Vec::new();
        let mut requests = Vec::new();
        for _ in 0..10_000 {
            match step(expr, st, reply)? {
                Outcome::Continue(s) => {
                    st = s;
                    reply = Reply::None;
                }
                Outcome::Piece(s, p) => {
                    pieces.push(p);
                    st = s;
                    reply = Reply::None;
                }
                Outcome::Need(s, r) => {
                    requests.push(r);
                    reply = self.answer(frame, func, enc, r);
                    st = s;
                }
                Outcome::Done(f) => {
                    return Ok(Eval {
                        finished: f,
                        pieces,
                        expr: expr.to_vec(),
                        requests,
                    })
                }
            }
        }
        panic!("evaluation did not finish");
    }

    fn answer(&self, frame: usize, func: usize, enc: Encoding, r: Request) -> Reply {
        let v = |o: Option<u64>| match o {
            Some(x) => Reply::Value(x),
            None => Reply::Unavailable,
        };
        match r {
            Request::Register { reg } => v(self.reg(frame, reg)),
            Request::Cfa => Reply::Value(self.hit.frames[frame].cfa),
            Request::Memory { addr, size } => v(self.mem(addr, size as usize).map(|b| le(&b))),
            Request::FrameBase => v(self.frame_base(frame, func)),
            Request::DebugAddr { index } => {
                let d = &self.dw.dies[func];
                let u = &self.dw.units[d.unit];
                v(ldb_dwarf::tables::address(
                    self.sects.get(".debug_addr"),
                    enc.address_size,
                    u.bases.addr_base,
                    index,
                )
                .ok())
            }
            Request::BaseType { die } => {
                let d = &self.dw.dies[func];
                let u = &self.dw.units[d.unit];
                match self.dw.die(u.header.offset + die as usize) {
                    Some(t) if t.tag == DW_TAG_base_type => {
                        match (t.udata(DW_AT_byte_size), t.udata(DW_AT_encoding)) {
                            (Some(s), Some(e)) => Reply::BaseType {
                                size: s as u8,
                                encoding: e as u8,
                            },
                            _ => Reply::Unavailable,
                        }
                    }
                    _ => Reply::Unavailable,
                }
            }
            Request::EntryRegister { reg } if frame == 0 => v(self.entry_register(reg)),
            _ => Reply::Unavailable,
        }
    }

    /// `DW_AT_frame_base` of the function, evaluated in the frame.
    fn frame_base(&self, frame: usize, func: usize) -> Option<u64> {
        if self.nest > 4 {
            return None;
        }
        let d = &self.dw.dies[func];
        let e = self.expr_of(d, DW_AT_frame_base, frame)?;
        let sub = Ctx {
            nest: self.nest + 1,
            ..*self
        };
        match sub
            .eval(frame, func, &e, self.dw.units[d.unit].enc, false)
            .ok()?
            .finished
            .location
        {
            Location::Memory(a) => Some(a),
            Location::Register(r) => self.reg(frame, r),
            Location::Value(v) => Some(v.bits),
            _ => None,
        }
    }

    /// The value register `reg` had on entry to frame 0's function: the
    /// caller's call site for the return address names it in a call site
    /// parameter; evaluate its value expression in the caller's frame.
    fn entry_register(&self, reg: u64) -> Option<u64> {
        let ret = self.hit.frames[1].pc - self.bias;
        let caller = self.function_at(ret - 1)?;
        for i in self.dw.subtree(caller) {
            let cs = &self.dw.dies[i];
            let is_site = cs.tag == DW_TAG_call_site || cs.tag == DW_TAG_GNU_call_site;
            if !is_site {
                continue;
            }
            let at = cs
                .attr(DW_AT_call_return_pc)
                .and_then(|a| a.address)
                .or_else(|| {
                    if cs.tag == DW_TAG_GNU_call_site {
                        cs.attr(DW_AT_low_pc).and_then(|a| a.address)
                    } else {
                        None
                    }
                });
            if at != Some(ret) {
                continue;
            }
            for p in self.dw.children(i) {
                let pd = &self.dw.dies[p];
                if pd.tag != DW_TAG_call_site_parameter && pd.tag != DW_TAG_GNU_call_site_parameter
                {
                    continue;
                }
                let Some(l) = pd.attr(DW_AT_location).and_then(|a| a.expr.clone()) else {
                    continue;
                };
                let names_reg = match l.as_slice() {
                    [c] if (0x50..=0x6f).contains(c) => (*c - 0x50) as u64 == reg,
                    [0x90, rest @ ..] => ldb_expr::uleb(rest, 0)
                        .map(|(r, _)| r == reg)
                        .unwrap_or(false),
                    _ => false,
                };
                if !names_reg {
                    continue;
                }
                let val = pd
                    .attr(DW_AT_call_value)
                    .or_else(|| pd.attr(DW_AT_GNU_call_site_value))?
                    .expr
                    .clone()?;
                let sub = Ctx {
                    nest: self.nest + 1,
                    ..*self
                };
                let r = sub
                    .eval(1, caller, &val, self.dw.units[pd.unit].enc, true)
                    .ok()?;
                return match r.finished.location {
                    Location::Value(v) => Some(v.bits),
                    _ => None,
                };
            }
            return None;
        }
        None
    }

    /// The bytes a location designates, `size` of them; `None` for each byte
    /// that is unknown (optimised out, unreadable).
    fn bytes_of(&self, loc: Location, expr: &[u8], size: usize, frame: usize) -> Vec<Option<u8>> {
        let mut out = vec![None; size];
        let fill = |out: &mut Vec<Option<u8>>, at: usize, b: &[Option<u8>]| {
            for (i, x) in b.iter().enumerate() {
                if at + i < out.len() {
                    out[at + i] = *x;
                }
            }
        };
        let some = |b: Vec<u8>| b.into_iter().map(Some).collect::<Vec<_>>();
        match loc {
            Location::Memory(a) => {
                if let Some(b) = self.mem(a, size) {
                    fill(&mut out, 0, &some(b));
                }
            }
            Location::Register(r) => {
                if let Some(v) = self.reg(frame, r) {
                    fill(&mut out, 0, &some(v.to_le_bytes()[..size.min(8)].to_vec()));
                }
            }
            Location::Value(v) => fill(
                &mut out,
                0,
                &some(v.bits.to_le_bytes()[..size.min(8)].to_vec()),
            ),
            Location::Bytes(o, n) => fill(&mut out, 0, &some(expr[o..o + n.min(size)].to_vec())),
            _ => {}
        }
        out
    }
}

fn le(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |a, &x| (a << 8) | x as u64)
}

// ---------------------------------------------------------------------------
// Comparison

#[derive(Default, Debug)]
struct Stats {
    vars: usize,
    address_match: usize,
    value_match: usize,
    optimized_out: usize,
    implicit_pointer: usize,
    pieces: usize,
    lists: usize,
    entry_values: usize,
    frame_base: usize,
    typed: usize,
    skipped: HashMap<String, usize>,
    /// Why we had no value where gdb said optimised out.
    opt_reasons: HashMap<String, usize>,
}

impl Stats {
    fn skip(&mut self, why: &str) {
        *self.skipped.entry(why.to_string()).or_default() += 1;
    }
}

/// Finds the variable's entry in the function's subtree, outside inlined
/// subroutines.
fn find_var(dw: &Dwarf, func: usize, name: &str) -> Option<usize> {
    let r = dw.subtree(func);
    let mut skip_below: Option<usize> = None;
    for i in r {
        let d = &dw.dies[i];
        if let Some(depth) = skip_below {
            if d.depth > depth {
                continue;
            }
            skip_below = None;
        }
        if d.tag == DW_TAG_inlined_subroutine || d.tag == DW_TAG_subprogram {
            skip_below = Some(d.depth);
            continue;
        }
        if (d.tag == DW_TAG_variable || d.tag == DW_TAG_formal_parameter)
            && dw.name_of(d).as_deref() == Some(name)
        {
            return Some(i);
        }
    }
    None
}

fn check_var(ctx: &Ctx, func: usize, v: &Var, st: &mut Stats) -> Result<(), String> {
    let dw = ctx.dw;
    let Some(vi) = find_var(dw, func, &v.name) else {
        st.skip("no DIE");
        return Ok(());
    };
    let d = &dw.dies[vi];
    if d.attr(DW_AT_location).is_none() {
        if d.attr(DW_AT_const_value).is_some() {
            st.skip("const_value");
        } else if v.value == GdbValue::OptimizedOut {
            st.optimized_out += 1;
        } else {
            st.skip("no location, gdb has a value");
        }
        return Ok(());
    }
    if d.attr(DW_AT_location).unwrap().list.is_some() {
        st.lists += 1;
    }
    let enc = dw.units[d.unit].enc;
    let expr = ctx.expr_of(d, DW_AT_location, 0);
    let result = expr.as_ref().map(|e| ctx.eval(0, func, e, enc, false));
    st.vars += 1;
    // The bytes we designate.
    let (ours, our_addr, why): (Vec<Option<u8>>, Option<u64>, String) = match &result {
        None => (vec![None; v.size], None, "no list entry".into()),
        Some(Err(e)) => (vec![None; v.size], None, format!("error {e:?}")),
        Some(Ok(r)) => {
            if r.requests.iter().any(|q| {
                matches!(
                    q,
                    Request::EntryRegister { .. } | Request::EntryValue { .. }
                )
            }) {
                st.entry_values += 1;
            }
            if r.requests.contains(&Request::FrameBase) {
                st.frame_base += 1;
            }
            if r.requests
                .iter()
                .any(|q| matches!(q, Request::BaseType { .. }))
            {
                st.typed += 1;
            }
            match r.finished.location {
                Location::ImplicitPointer(_, _) => {
                    st.implicit_pointer += 1;
                    if v.addr.is_some() {
                        return Err(format!(
                            "{}: implicit pointer, gdb has address {:x?}",
                            v.name, v.addr
                        ));
                    }
                    return Ok(());
                }
                Location::Pieces(_) => {
                    st.pieces += 1;
                    let mut out = vec![None; v.size];
                    let mut bit = 0u64;
                    for p in &r.pieces {
                        if p.size_bits % 8 != 0 || p.offset_bits != 0 || !bit.is_multiple_of(8) {
                            st.skip("bit pieces");
                            return Ok(());
                        }
                        let n = (p.size_bits / 8) as usize;
                        let b = ctx.bytes_of(p.location, &r.expr, n, 0);
                        for (i, x) in b.into_iter().enumerate() {
                            let at = (bit / 8) as usize + i;
                            if at < out.len() {
                                out[at] = x;
                            }
                        }
                        bit += p.size_bits;
                    }
                    (out, None, "pieces".into())
                }
                Location::Memory(a) => (
                    ctx.bytes_of(r.finished.location, &r.expr, v.size, 0),
                    Some(a),
                    "memory".into(),
                ),
                loc => (
                    ctx.bytes_of(loc, &r.expr, v.size, 0),
                    None,
                    format!("{loc:?}"),
                ),
            }
        }
    };
    let expr_hex = expr
        .as_ref()
        .map(|e| format!("{e:02x?}"))
        .unwrap_or_default();
    if v.addr != our_addr {
        return Err(format!(
            "{}: address {:x?} vs gdb {:x?} ({why}) expr {expr_hex}",
            v.name, our_addr, v.addr
        ));
    }
    if our_addr.is_some() {
        st.address_match += 1;
    }
    match &v.value {
        GdbValue::Bytes(b) => {
            if b.len() != v.size {
                st.skip("gdb size differs");
                return Ok(());
            }
            if our_addr.is_some() && ctx.mem(our_addr.unwrap(), v.size).is_none() {
                // Outside the stack dump (a static): the address was compared.
                st.skip("memory outside the dump, address compared");
                return Ok(());
            }
            let mine: Option<Vec<u8>> = ours.iter().copied().collect();
            match mine {
                Some(m) if &m == b => {
                    st.value_match += 1;
                    Ok(())
                }
                Some(m) => Err(format!(
                    "{}: bytes {m:02x?} vs gdb {b:02x?} ({why}) expr {expr_hex}",
                    v.name
                )),
                None => Err(format!(
                    "{}: we have {ours:02x?}, gdb has {b:02x?} ({why}) expr {expr_hex}",
                    v.name
                )),
            }
        }
        GdbValue::OptimizedOut | GdbValue::Error => {
            if ours.iter().all(|x| x.is_some()) && v.size > 0 {
                Err(format!(
                    "{}: gdb has no value, we have {ours:02x?} ({why}) expr {expr_hex}",
                    v.name
                ))
            } else {
                st.optimized_out += 1;
                let key = if why.starts_with("Value") || why.starts_with("Register") {
                    "unavailable register or bytes".to_string()
                } else {
                    why.clone()
                };
                *st.opt_reasons.entry(key).or_default() += 1;
                Ok(())
            }
        }
    }
}

fn check_binary(exe: &Path, dump: &str, st: &mut Stats) -> Vec<String> {
    let (main_rt, hits) = parse_dump(dump);
    let sects = Sects::load(exe);
    let dw = load(&sects);
    let main = dw
        .dies
        .iter()
        .find(|d| {
            d.tag == DW_TAG_subprogram && d.name() == Some("main") && dw.pc_range(d).is_some()
        })
        .expect("main");
    let bias = main_rt - dw.pc_range(main).unwrap().0;
    let mut errs = Vec::new();
    if hits.len() != 15 {
        errs.push(format!("{} hits, expected 15", hits.len()));
    }
    for h in &hits {
        let ctx = Ctx {
            dw: &dw,
            sects: &sects,
            hit: h,
            bias,
            nest: 0,
        };
        let Some(func) = ctx.function_at(ctx.lookup_pc(0)) else {
            errs.push(format!("hit {}: no function at {:x}", h.id, h.frames[0].pc));
            continue;
        };
        if dw.name_of(&dw.dies[func]).as_deref() != Some(h.frames[0].name.as_str()) {
            errs.push(format!(
                "hit {}: function {:?} vs gdb {}",
                h.id,
                dw.name_of(&dw.dies[func]),
                h.frames[0].name
            ));
            continue;
        }
        for v in &h.vars {
            if let Err(e) = check_var(&ctx, func, v, st) {
                errs.push(format!("hit {} {}: {e}", h.id, h.frames[0].name));
            }
        }
    }
    errs
}

fn gdb_works(dir: &Path) -> bool {
    let src = dir.join("probe.c");
    std::fs::write(&src, "int main(void) { return 0; }\n").unwrap();
    let exe = dir.join("probe");
    let ok = Command::new("cc")
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        return false;
    }
    Command::new("gdb")
        .args(["-nx", "-batch", "-ex", "run"])
        .arg(&exe)
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("exited normally"))
}

#[test]
fn locations_against_gdb() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ldb-expr-e2e");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    if !gdb_works(&root) {
        eprintln!(
            "gdb cannot run a process here (or no C compiler); skipping the end-to-end oracle"
        );
        return;
    }
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let script = data.join("gdbdump.py");
    let mut jobs = Vec::new();
    for cc in ["gcc", "clang"] {
        for opt in ["-O0", "-O2"] {
            for dwv in ["-gdwarf-4", "-gdwarf-5"] {
                for pie in ["-fPIE -pie", "-fno-pie -no-pie"] {
                    jobs.push((cc, opt, dwv, pie));
                }
            }
        }
    }
    let failures = Mutex::new(Vec::<String>::new());
    let totals = Mutex::new(Stats::default());
    let runs = Mutex::new(0usize);
    let skipped = Mutex::new(Vec::<String>::new());
    std::thread::scope(|scope| {
        for (i, (cc, opt, dwv, pie)) in jobs.iter().enumerate() {
            let (root, data, script, failures, totals, runs, skipped) =
                (&root, &data, &script, &failures, &totals, &runs, &skipped);
            scope.spawn(move || {
                let exe = root.join(format!("e{i}"));
                let out = Command::new(cc)
                    .args([*opt, *dwv, "-g", "-gz=none", "-w"])
                    .args(pie.split(' '))
                    .arg(data.join("exprs.c"))
                    .arg("-o")
                    .arg(&exe)
                    .output();
                match out {
                    Ok(o) if o.status.success() => {}
                    _ => {
                        skipped
                            .lock()
                            .unwrap()
                            .push(format!("{cc} {opt} {dwv} {pie}"));
                        return;
                    }
                }
                let dump_path = root.join(format!("e{i}.dump"));
                let g = Command::new("gdb")
                    .args(["-nx", "-batch", "-x"])
                    .arg(script)
                    .arg(&exe)
                    .env("LDB_EXPR_OUT", &dump_path)
                    .output()
                    .unwrap();
                let dump = std::fs::read_to_string(&dump_path).unwrap_or_default();
                if !dump.contains("\ndone") {
                    failures.lock().unwrap().push(format!(
                        "{cc} {opt} {dwv} {pie}: gdb script failed: {}",
                        String::from_utf8_lossy(&g.stderr)
                    ));
                    return;
                }
                let mut st = Stats::default();
                let errs = check_binary(&exe, &dump, &mut st);
                *runs.lock().unwrap() += 1;
                let mut t = totals.lock().unwrap();
                t.vars += st.vars;
                t.address_match += st.address_match;
                t.value_match += st.value_match;
                t.optimized_out += st.optimized_out;
                t.implicit_pointer += st.implicit_pointer;
                t.pieces += st.pieces;
                t.lists += st.lists;
                t.entry_values += st.entry_values;
                t.frame_base += st.frame_base;
                t.typed += st.typed;
                for (k, v) in st.skipped {
                    *t.skipped.entry(k).or_default() += v;
                }
                for (k, v) in st.opt_reasons {
                    *t.opt_reasons.entry(k).or_default() += v;
                }
                if !errs.is_empty() {
                    let mut f = failures.lock().unwrap();
                    f.push(format!("{cc} {opt} {dwv} {pie}: {} mismatches", errs.len()));
                    f.extend(errs);
                }
            });
        }
    });
    let t = totals.into_inner().unwrap();
    let sk = skipped.into_inner().unwrap();
    if !sk.is_empty() {
        eprintln!("skipped configurations (compiler missing or failed): {sk:?}");
    }
    eprintln!(
        "e2e: {} binaries, {} variables evaluated: {} addresses and {} values equal to gdb's, {} optimised out in both ({:?}), {} implicit pointers; \
         {} from location lists, {} composite, {} used the frame base, {} entry values, {} typed; not compared: {:?}",
        runs.into_inner().unwrap(),
        t.vars,
        t.address_match,
        t.value_match,
        t.optimized_out,
        t.opt_reasons,
        t.implicit_pointer,
        t.lists,
        t.pieces,
        t.frame_base,
        t.entry_values,
        t.typed,
        t.skipped
    );
    let f = failures.into_inner().unwrap();
    assert!(f.is_empty(), "mismatches:\n{}", f.join("\n"));
}
