//! Shared test helpers: a small assembler for `.eh_frame`/`.debug_frame`
//! entries (after the one in ldb-cfi's tests), a world of modules and
//! memory, and a driver that answers the unwinder's requests from it.

#![allow(dead_code)]

use std::collections::HashMap;

use ldb_bytes::leb128::{write_signed, write_unsigned};
use ldb_cfi::UnwindContext;
use ldb_unwind::x86_64::CODE_WINDOW;
use ldb_unwind::{
    step, Error, Frame, Outcome, Regs, Reply, Request, SectionInfo, Sections, State, Stop,
};

// ------------------------------------------------------------- assembling

pub fn uleb(v: &mut Vec<u8>, x: u64) {
    write_unsigned(x, v);
}
pub fn sleb(v: &mut Vec<u8>, x: i64) {
    write_signed(x, v);
}

pub const DW_EH_PE_ABSPTR: u8 = 0x00;

/// A CIE: augmentation string, code/data alignment, RA column, initial
/// instructions. `eh` selects the `.eh_frame` form (else `.debug_frame`
/// version 4). FDE addresses are absolute 8-byte (`absptr`).
pub fn cie(eh: bool, aug: &str, ra: u64, instructions: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    if eh {
        b.extend_from_slice(&0u32.to_le_bytes());
        b.push(1);
    } else {
        b.extend_from_slice(&u32::MAX.to_le_bytes());
        b.push(4);
    }
    b.extend_from_slice(aug.as_bytes());
    b.push(0);
    if !eh {
        b.push(8); // address size
        b.push(0); // segment selector size
    }
    uleb(&mut b, 1);
    sleb(&mut b, -8);
    if eh {
        b.push(ra as u8);
    } else {
        uleb(&mut b, ra);
    }
    if aug.starts_with('z') {
        // only `R` (and `S`, which has no data) are used here
        let n = aug.matches('R').count();
        uleb(&mut b, n as u64);
        b.extend(std::iter::repeat_n(DW_EH_PE_ABSPTR, n));
    }
    b.extend_from_slice(instructions);
    entry(&b)
}

pub fn entry(body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&(body.len() as u32).to_le_bytes());
    v.extend_from_slice(body);
    v
}

/// An FDE at section offset `at` for the CIE at `cie_off`, covering
/// `[start, start + len)`. `z`: the CIE has augmentation data.
pub fn fde(
    eh: bool,
    at: usize,
    cie_off: usize,
    start: u64,
    len: u64,
    z: bool,
    ins: &[u8],
) -> Vec<u8> {
    let mut b = Vec::new();
    if eh {
        b.extend_from_slice(&((at + 4 - cie_off) as u32).to_le_bytes());
    } else {
        b.extend_from_slice(&(cie_off as u32).to_le_bytes());
    }
    b.extend_from_slice(&start.to_le_bytes());
    b.extend_from_slice(&len.to_le_bytes());
    if z {
        uleb(&mut b, 0);
    }
    b.extend_from_slice(ins);
    entry(&b)
}

/// A section with one CIE (instructions `cie_ins`, augmentation `aug`) and
/// one FDE per `(start, len, instructions)`.
pub fn section(
    eh: bool,
    aug: &str,
    ra: u64,
    cie_ins: &[u8],
    fdes: &[(u64, u64, Vec<u8>)],
) -> Vec<u8> {
    let mut s = cie(eh, aug, ra, cie_ins);
    for (start, len, ins) in fdes {
        let at = s.len();
        let f = fde(eh, at, 0, *start, *len, aug.starts_with('z'), ins);
        s.extend_from_slice(&f);
    }
    if eh {
        s.extend_from_slice(&0u32.to_le_bytes());
    }
    s
}

/// An `.eh_frame_hdr` at `hdr_addr` for an `.eh_frame` at `eh_addr`, with
/// a sorted table of (initial location, FDE address), all `absptr`.
pub fn eh_frame_hdr(eh_addr: u64, table: &[(u64, u64)]) -> Vec<u8> {
    let mut b = vec![1, DW_EH_PE_ABSPTR, 0x03 /* udata4 */, DW_EH_PE_ABSPTR];
    b.extend_from_slice(&eh_addr.to_le_bytes());
    b.extend_from_slice(&(table.len() as u32).to_le_bytes());
    for (loc, f) in table {
        b.extend_from_slice(&loc.to_le_bytes());
        b.extend_from_slice(&f.to_le_bytes());
    }
    b
}

/// Section offsets of the FDEs of a section built by `section`.
pub fn fde_offsets(sec: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut off = 0;
    while off + 4 <= sec.len() {
        let len = u32::from_le_bytes(sec[off..off + 4].try_into().unwrap()) as usize;
        if len == 0 || off + 8 > sec.len() || len >= 0xffff_fff0 {
            break;
        }
        let id = u32::from_le_bytes(sec[off + 4..off + 8].try_into().unwrap());
        if id != 0 && id != u32::MAX {
            out.push(off);
        }
        off += 4 + len;
    }
    out
}

// ------------------------------------------------------------------ world

/// A module: the address range it covers, what `Reply::Sections` says, and
/// the section bytes.
#[derive(Clone, Debug, Default)]
pub struct Module {
    pub lo: u64,
    pub hi: u64,
    pub info: Option<SectionInfo>,
    pub hdr: Vec<u8>,
    pub eh: Vec<u8>,
    pub dbg: Vec<u8>,
}

pub fn info() -> SectionInfo {
    SectionInfo {
        eh_frame_hdr_addr: 0,
        eh_frame_addr: 0,
        has_text_base: false,
        text_base: 0,
        has_data_base: false,
        data_base: 0,
        load_bias: 0,
        has_function_start: false,
        function_start: 0,
    }
}

/// Modules, memory and answers to forwarded expression requests.
#[derive(Default)]
pub struct World {
    pub modules: Vec<Module>,
    pub mem: HashMap<u64, u8>,
    pub forward: HashMap<String, Reply>,
}

impl World {
    pub fn put(&mut self, addr: u64, v: u64) {
        for (i, b) in v.to_le_bytes().iter().enumerate() {
            self.mem.insert(addr.wrapping_add(i as u64), *b);
        }
    }
    pub fn put_bytes(&mut self, addr: u64, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.mem.insert(addr.wrapping_add(i as u64), *b);
        }
    }
    pub fn read(&self, addr: u64, n: usize) -> Option<Vec<u8>> {
        (0..n as u64)
            .map(|i| self.mem.get(&addr.wrapping_add(i)).copied())
            .collect()
    }
    pub fn module(&self, pc: u64) -> Option<&Module> {
        self.modules.iter().find(|m| m.lo <= pc && pc < m.hi)
    }
}

/// What one unwind step did.
#[derive(Debug)]
pub struct Trace {
    pub result: Result<Outcome, Error>,
    pub requests: Vec<Request>,
}

impl Trace {
    pub fn frame(&self) -> Frame {
        match self.result {
            Ok(Outcome::Done(f)) => f,
            ref r => panic!("expected a frame, got {r:?}; requests {:?}", self.requests),
        }
    }
    pub fn stop(&self) -> Stop {
        match self.result {
            Ok(Outcome::Stop(s)) => s,
            ref r => panic!("expected a stop, got {r:?}; requests {:?}", self.requests),
        }
    }
}

/// Runs one unwind step of `frame`, answering every request from `w`.
pub fn unwind(w: &World, frame: Frame) -> Trace {
    let mut ctx = UnwindContext::new();
    let mut st = State::new(frame);
    let mut reply = Reply::None;
    let mut cur: Option<&Module> = None;
    let mut requests = Vec::new();
    for _ in 0..100_000 {
        let secs = match cur {
            Some(m) => Sections {
                eh_frame_hdr: &m.hdr,
                eh_frame: &m.eh,
                debug_frame: &m.dbg,
            },
            None => Sections::none(),
        };
        match step(secs, st, reply, &mut ctx) {
            Ok(Outcome::Continue(s)) => {
                st = s;
                reply = Reply::None;
            }
            Ok(Outcome::Need(s, req)) => {
                requests.push(req);
                st = s;
                reply = match req {
                    Request::Sections { pc } => match w.module(pc) {
                        Some(m) if m.info.is_some() => {
                            cur = Some(m);
                            Reply::Sections(m.info.unwrap())
                        }
                        _ => Reply::NoSections,
                    },
                    Request::Memory { addr, size } => match w.read(addr, size as usize) {
                        Some(b) => {
                            let mut v = [0u8; 8];
                            v[..b.len()].copy_from_slice(&b);
                            Reply::Memory(u64::from_le_bytes(v))
                        }
                        None => Reply::Unreadable,
                    },
                    Request::Code { addr } => match w.read(addr, CODE_WINDOW) {
                        Some(b) => Reply::Code(b.try_into().unwrap()),
                        None => Reply::Unreadable,
                    },
                    Request::Expr(r) => *w
                        .forward
                        .get(&format!("{r:?}"))
                        .unwrap_or(&Reply::Unreadable),
                };
            }
            other => {
                return Trace {
                    result: other,
                    requests,
                }
            }
        }
    }
    panic!("unwind step did not finish");
}

/// A register set from (DWARF number, value) pairs.
pub fn regs(pairs: &[(u64, u64)]) -> Regs {
    let mut r = Regs::empty();
    for (n, v) in pairs {
        r = r.with(*n, *v);
    }
    r
}
