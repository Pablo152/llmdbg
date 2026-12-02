//! Shared test helpers: a byte assembler for expressions and a mock target
//! that answers every kind of request, with a driver that runs the state
//! machine to completion.

#![allow(dead_code)]

pub mod dwarf;

use std::collections::HashMap;

use ldb_bytes::leb128;
use ldb_expr::{step, Encoding, Error, Finished, Location, Outcome, Piece, Reply, Request, State};

pub const ENC64: Encoding = Encoding {
    version: 5,
    address_size: 8,
    offset_size: 4,
};

pub const ENC32: Encoding = Encoding {
    version: 5,
    address_size: 4,
    offset_size: 4,
};

/// A little-endian expression assembler.
#[derive(Default, Clone)]
pub struct Asm(pub Vec<u8>);

impl Asm {
    pub fn new() -> Asm {
        Asm(Vec::new())
    }
    pub fn op(mut self, c: u8) -> Asm {
        self.0.push(c);
        self
    }
    pub fn u8(self, v: u8) -> Asm {
        self.op(v)
    }
    pub fn u16(mut self, v: u16) -> Asm {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn i16(self, v: i16) -> Asm {
        self.u16(v as u16)
    }
    pub fn u32(mut self, v: u32) -> Asm {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u64(mut self, v: u64) -> Asm {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn uleb(mut self, v: u64) -> Asm {
        leb128::write_unsigned(v, &mut self.0);
        self
    }
    pub fn sleb(mut self, v: i64) -> Asm {
        leb128::write_signed(v, &mut self.0);
        self
    }
    pub fn bytes(mut self, b: &[u8]) -> Asm {
        self.0.extend_from_slice(b);
        self
    }
    pub fn v(self) -> Vec<u8> {
        self.0
    }
}

/// A mock target. Missing entries answer `Reply::Unavailable`.
#[derive(Default, Clone)]
pub struct Env {
    pub regs: HashMap<u64, u64>,
    pub mem: HashMap<u64, u8>,
    /// Memory in non-default address spaces: (space, addr) -> byte.
    pub xmem: HashMap<(u64, u64), u8>,
    pub frame_base: Option<u64>,
    pub cfa: Option<u64>,
    pub tls_base: Option<u64>,
    pub debug_addr: Vec<u64>,
    pub object: Option<u64>,
    pub entry_regs: HashMap<u64, u64>,
    /// Answer to every general `EntryValue` request.
    pub entry_value: Option<u64>,
    pub params: HashMap<u64, u64>,
    pub vars: HashMap<u64, u64>,
    /// Base types: die -> (size, encoding).
    pub types: HashMap<u64, (u8, u8)>,
    /// Location expressions of DIEs for `DW_OP_call*` (unit offsets; for
    /// `call_ref` the same map is used). `Some(vec![])` is never needed:
    /// a DIE absent from the map has no location.
    pub calls: HashMap<u64, Vec<u8>>,
}

impl Env {
    pub fn write(&mut self, addr: u64, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.mem.insert(addr.wrapping_add(i as u64), *b);
        }
    }

    pub fn read(&self, addr: u64, size: u8) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..size as u64 {
            let b = *self.mem.get(&addr.wrapping_add(i))?;
            v |= (b as u64) << (8 * i);
        }
        Some(v)
    }

    fn xread(&self, space: u64, addr: u64, size: u8) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..size as u64 {
            let b = *self.xmem.get(&(space, addr.wrapping_add(i)))?;
            v |= (b as u64) << (8 * i);
        }
        Some(v)
    }

    /// The reply to `r`, and for calls the expression to push.
    pub fn answer(&self, r: Request) -> (Reply, Option<Vec<u8>>) {
        let val = |o: Option<u64>| match o {
            Some(v) => Reply::Value(v),
            None => Reply::Unavailable,
        };
        match r {
            Request::Memory { addr, size } => (val(self.read(addr, size)), None),
            Request::XMemory { space, addr, size } => (val(self.xread(space, addr, size)), None),
            Request::Register { reg } => (val(self.regs.get(&reg).copied()), None),
            Request::FrameBase => (val(self.frame_base), None),
            Request::Cfa => (val(self.cfa), None),
            Request::Tls { offset } => (val(self.tls_base.map(|b| b.wrapping_add(offset))), None),
            Request::DebugAddr { index } => {
                (val(self.debug_addr.get(index as usize).copied()), None)
            }
            Request::ObjectAddress => (val(self.object), None),
            Request::EntryRegister { reg } => (val(self.entry_regs.get(&reg).copied()), None),
            Request::EntryValue { .. } => (val(self.entry_value), None),
            Request::ParameterRef { die } => (val(self.params.get(&die).copied()), None),
            Request::VariableValue { die } => (val(self.vars.get(&die).copied()), None),
            Request::BaseType { die } => match self.types.get(&die) {
                Some(&(size, encoding)) => (Reply::BaseType { size, encoding }, None),
                None => (Reply::Unavailable, None),
            },
            Request::CallUnit { die } | Request::CallRef { die } => match self.calls.get(&die) {
                Some(e) => (Reply::CallBody, Some(e.clone())),
                None => (Reply::CallEmpty, None),
            },
        }
    }
}

/// Everything one evaluation produced.
#[derive(Debug, Clone)]
pub struct Run {
    pub finished: Finished,
    pub pieces: Vec<Piece>,
    pub requests: Vec<Request>,
    pub steps: u64,
}

/// Upper bound on steps in the driver; a correct evaluator never needs it
/// for the finite test expressions, except deliberate loops.
pub const DRIVER_CAP: u64 = 100_000;

/// Runs `expr` from `st` to the end, answering requests from `env`.
pub fn drive(env: &Env, expr: &[u8], st: State) -> Result<Run, Error> {
    let mut exprs: Vec<Vec<u8>> = vec![expr.to_vec()];
    let mut st = st;
    let mut reply = Reply::None;
    let mut pieces = Vec::new();
    let mut requests = Vec::new();
    let mut n = 0u64;
    loop {
        n += 1;
        if n > DRIVER_CAP {
            return Err(Error::OutOfFuel);
        }
        let depth = st.depth();
        assert!(depth < exprs.len(), "depth {depth} without an expression");
        let cur = exprs[depth].clone();
        match step(&cur, st, reply)? {
            Outcome::Continue(s) => {
                if s.depth() < depth {
                    exprs.truncate(s.depth() + 1);
                }
                st = s;
                reply = Reply::None;
            }
            Outcome::Need(s, r) => {
                requests.push(r);
                let (rep, body) = env.answer(r);
                if let Some(b) = body {
                    exprs.truncate(s.depth() + 1);
                    exprs.push(b);
                }
                st = s;
                reply = rep;
            }
            Outcome::Piece(s, p) => {
                pieces.push(p);
                st = s;
                reply = Reply::None;
            }
            Outcome::Done(f) => {
                return Ok(Run {
                    finished: f,
                    pieces,
                    requests,
                    steps: n,
                })
            }
        }
    }
}

pub fn eval_loc(env: &Env, enc: Encoding, bias: u64, expr: &[u8]) -> Result<Run, Error> {
    drive(env, expr, State::location(enc, bias)?)
}

pub fn loc(env: &Env, expr: &[u8]) -> Result<Location, Error> {
    Ok(eval_loc(env, ENC64, 0, expr)?.finished.location)
}

/// Value-mode result bits.
pub fn val_enc(env: &Env, enc: Encoding, expr: &[u8]) -> Result<u64, Error> {
    let r = drive(env, expr, State::value(enc, 0)?)?;
    match r.finished.location {
        Location::Value(v) => Ok(v.bits),
        other => panic!("value mode gave {other:?}"),
    }
}

pub fn val(env: &Env, expr: &[u8]) -> Result<u64, Error> {
    val_enc(env, ENC64, expr)
}
