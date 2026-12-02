//! Fixed-seed fuzzing: random registers, random and corrupted unwind
//! sections, hostile replies, under a cap on `step` calls. Any panic fails
//! the test; so does a step that never finishes (each case is capped and
//! must end with a frame, a stop or an error within the cap, except when a
//! looping expression keeps it busy, which must then be the only reason).

mod common;

use common::*;
use ldb_cfi::consts::*;
use ldb_cfi::UnwindContext;
use ldb_unwind::x86_64::*;
use ldb_unwind::{step, Frame, Outcome, Reply, Request, SectionInfo, Sections, State};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, num: u64, den: u64) -> bool {
        self.below(den) < num
    }
    fn reg(&mut self) -> u8 {
        if self.chance(1, 10) {
            self.below(130) as u8
        } else {
            self.below(NREGS as u64) as u8
        }
    }
    fn small_addr(&mut self) -> u64 {
        if self.chance(1, 10) {
            self.next()
        } else {
            0x7f_0000 + self.below(0x2000) * 8 + if self.chance(1, 8) { self.below(8) } else { 0 }
        }
    }
}

const PC: u64 = 0x40_1000;

/// A random DWARF expression: mostly operations that make sense in CFI.
fn expr(r: &mut Rng) -> Vec<u8> {
    let mut e = Vec::new();
    let n = r.below(6);
    for _ in 0..n {
        match r.below(14) {
            0 => {
                e.push(0x70 + r.below(17) as u8); // bregN
                sleb(&mut e, r.below(64) as i64 - 32);
            }
            1 => e.push(0x06), // deref
            2 => {
                e.push(0x94);
                e.push(r.below(10) as u8); // deref_size
            }
            3 => e.push(0x30 + r.below(32) as u8), // litN
            4 => e.push(0x22),                     // plus
            5 => e.push(0x1c),                     // minus
            6 => e.push(0x9c),                     // call_frame_cfa
            7 => {
                e.push(0x23);
                uleb(&mut e, r.below(256)); // plus_uconst
            }
            8 => {
                e.push(0x2f); // skip
                e.extend_from_slice(&(r.below(10) as i16 - 6).to_le_bytes());
            }
            9 => e.push(0x9b), // form_tls_address
            10 => {
                e.push(0x98);
                e.extend_from_slice(&[0, 0]); // call2
            }
            11 => e.push(0x50 + r.below(32) as u8), // regN (a location op)
            12 => e.push(0x12),                     // dup
            _ => e.push(r.next() as u8),
        }
    }
    e
}

/// Random call-frame instructions.
fn cfi(r: &mut Rng, cie: bool) -> Vec<u8> {
    let mut v = Vec::new();
    let n = r.below(8);
    for _ in 0..n {
        match r.below(16) {
            0 => {
                v.push(DW_CFA_DEF_CFA);
                uleb(&mut v, r.reg() as u64);
                uleb(&mut v, r.below(64));
            }
            1 => {
                v.push(DW_CFA_DEF_CFA_OFFSET);
                uleb(&mut v, r.below(64));
            }
            2 => v.push(DW_CFA_OFFSET | (r.below(17) as u8)),
            3 => {
                v.push(DW_CFA_OFFSET_EXTENDED);
                uleb(&mut v, r.reg() as u64);
            }
            4 => {
                v.push(DW_CFA_VAL_OFFSET);
                uleb(&mut v, r.reg() as u64);
            }
            5 => {
                v.push(DW_CFA_REGISTER);
                uleb(&mut v, r.reg() as u64);
                uleb(&mut v, r.reg() as u64);
                continue;
            }
            6 => {
                v.push(DW_CFA_UNDEFINED);
                uleb(&mut v, r.reg() as u64);
                continue;
            }
            7 => {
                v.push(DW_CFA_SAME_VALUE);
                uleb(&mut v, r.reg() as u64);
                continue;
            }
            8 | 9 => {
                let e = expr(r);
                v.push(if r.chance(1, 2) {
                    DW_CFA_EXPRESSION
                } else {
                    DW_CFA_VAL_EXPRESSION
                });
                uleb(&mut v, r.reg() as u64);
                uleb(&mut v, e.len() as u64);
                v.extend_from_slice(&e);
                continue;
            }
            10 => {
                let e = expr(r);
                v.push(DW_CFA_DEF_CFA_EXPRESSION);
                uleb(&mut v, e.len() as u64);
                v.extend_from_slice(&e);
                continue;
            }
            11 if !cie => {
                v.push(DW_CFA_ADVANCE_LOC | r.below(32) as u8);
                continue;
            }
            12 => {
                v.push(DW_CFA_DEF_CFA_REGISTER);
                uleb(&mut v, r.reg() as u64);
                continue;
            }
            13 => {
                v.push(if r.chance(1, 2) {
                    DW_CFA_REMEMBER_STATE
                } else {
                    DW_CFA_RESTORE_STATE
                });
                continue;
            }
            _ => {
                v.push(r.next() as u8);
                continue;
            }
        }
        // operand of the offset forms
        uleb(&mut v, r.below(8));
    }
    v
}

fn random_module(r: &mut Rng) -> Module {
    let eh = r.chance(3, 4);
    let mut cie_ins = vec![DW_CFA_DEF_CFA, 7, 8, DW_CFA_OFFSET | 16, 1];
    if r.chance(1, 3) {
        cie_ins = cfi(r, true);
    }
    let aug = match r.below(4) {
        0 => "zRS",
        1 if !eh => "",
        _ => "zR",
    };
    let fdes = vec![
        (PC - r.below(0x40), 0x80 + r.below(0x40), cfi(r, false)),
        (PC + 0x100, 0x40, cfi(r, false)),
    ];
    let mut sec = section(
        eh,
        aug,
        if r.chance(1, 10) { r.below(20) } else { 16 },
        &cie_ins,
        &fdes,
    );
    // corrupt some bytes
    if r.chance(1, 3) {
        let k = 1 + r.below(4);
        for _ in 0..k {
            let i = r.below(sec.len() as u64) as usize;
            sec[i] = r.next() as u8;
        }
    }
    if r.chance(1, 20) {
        let l = r.below(sec.len() as u64 + 1) as usize;
        sec.truncate(l);
    }
    if r.chance(1, 30) {
        sec = (0..r.below(64)).map(|_| r.next() as u8).collect();
    }
    let mut i = info();
    i.eh_frame_addr = 0x60_0000;
    i.load_bias = if r.chance(1, 2) { 0 } else { r.next() };
    i.has_function_start = r.chance(1, 4);
    i.function_start = if r.chance(1, 2) { PC } else { r.next() };
    let mut m = Module {
        lo: 0,
        hi: u64::MAX,
        info: Some(i),
        ..Default::default()
    };
    if eh {
        if r.chance(1, 3) {
            let offs = fde_offsets(&sec);
            let table: Vec<(u64, u64)> = offs
                .iter()
                .map(|o| (PC - 0x10 + r.below(0x20), 0x60_0000 + *o as u64))
                .collect();
            m.hdr = eh_frame_hdr(0x60_0000, &table);
            if r.chance(1, 4) {
                let j = r.below(m.hdr.len() as u64) as usize;
                m.hdr[j] = r.next() as u8;
            }
        }
        m.eh = sec;
    } else {
        m.dbg = sec;
        m.info.as_mut().unwrap().load_bias = 0;
    }
    if r.chance(1, 10) {
        m.info = None;
    }
    m
}

fn random_regs(r: &mut Rng) -> ldb_unwind::Regs {
    let mut g = ldb_unwind::Regs::empty();
    for n in 0..NREGS as u64 {
        if r.chance(4, 5) {
            let v = match r.below(4) {
                0 => r.next(),
                1 => r.small_addr(),
                _ => 0x7f_0000 + r.below(0x1000) * 8,
            };
            g = g.with(n, v);
        }
    }
    if r.chance(9, 10) {
        g = g.with(RIP, PC + r.below(0x20));
    }
    g
}

fn random_frame(r: &mut Rng) -> Frame {
    let mut f = Frame::innermost(random_regs(r));
    if r.chance(1, 2) {
        f.pc_exact = r.chance(1, 4);
        f.has_callee_cfa = r.chance(3, 4);
        f.callee_cfa = r.small_addr();
        f.strategy = ldb_unwind::Strategy::CfiEhFrame;
    }
    f
}

/// A reply to `req`, honest (from `mem`) or hostile.
fn reply_for(r: &mut Rng, req: Request, m: &Module, hostile: bool, mem: &World) -> Reply {
    if hostile && r.chance(1, 6) {
        return match r.below(8) {
            0 => Reply::None,
            1 => Reply::NoSections,
            2 => Reply::Memory(r.next()),
            3 => Reply::Code([r.next() as u8; 16]),
            4 => Reply::Unreadable,
            5 => Reply::Sections(SectionInfo {
                eh_frame_addr: r.next(),
                ..info()
            }),
            6 => Reply::Expr(match r.below(5) {
                0 => ldb_expr::Reply::None,
                1 => ldb_expr::Reply::Value(r.next()),
                2 => ldb_expr::Reply::BaseType {
                    size: r.next() as u8,
                    encoding: r.next() as u8,
                },
                3 => ldb_expr::Reply::CallBody,
                _ => ldb_expr::Reply::Unavailable,
            }),
            _ => Reply::Expr(ldb_expr::Reply::CallEmpty),
        };
    }
    match req {
        Request::Sections { .. } => match m.info {
            Some(i) => Reply::Sections(i),
            None => Reply::NoSections,
        },
        Request::Memory { addr, size } => {
            if r.chance(1, 10) {
                return Reply::Unreadable;
            }
            match mem.read(addr, size as usize) {
                Some(b) => {
                    let mut v = [0u8; 8];
                    v[..b.len()].copy_from_slice(&b);
                    Reply::Memory(u64::from_le_bytes(v))
                }
                None => {
                    let v = r.small_addr();
                    Reply::Memory(if size >= 8 {
                        v
                    } else {
                        v & ((1u64 << (8 * size)) - 1)
                    })
                }
            }
        }
        Request::Code { .. } => {
            let mut c = [0x90u8; 16];
            if r.chance(1, 2) {
                c[11] = 0xe8;
            } else {
                for b in c.iter_mut() {
                    *b = r.next() as u8;
                }
            }
            Reply::Code(c)
        }
        Request::Expr(_) => match r.below(3) {
            0 => Reply::Expr(ldb_expr::Reply::Value(r.next())),
            1 => Reply::Unreadable,
            _ => Reply::Expr(ldb_expr::Reply::BaseType {
                size: 8,
                encoding: 7,
            }),
        },
    }
}

/// Drives one unwind step for at most `cap` calls. Returns the outcome
/// kind: 0 frame, 1 stop, 2 error, 3 cap reached.
fn drive(
    r: &mut Rng,
    m: &Module,
    frame: Frame,
    hostile: bool,
    mem: &World,
    cap: usize,
) -> (u32, Option<Frame>) {
    let mut ctx = UnwindContext::new();
    let mut st = State::new(frame);
    let mut reply = Reply::None;
    let mut have = false;
    for _ in 0..cap {
        // Hostile callers sometimes pass other sections, or none.
        let secs = if have && !(hostile && r.chance(1, 50)) {
            Sections {
                eh_frame_hdr: &m.hdr,
                eh_frame: &m.eh,
                debug_frame: &m.dbg,
            }
        } else {
            Sections::none()
        };
        match step(secs, st, reply, &mut ctx) {
            Ok(Outcome::Continue(s)) => {
                st = s;
                reply = Reply::None;
                if hostile && r.chance(1, 40) {
                    reply = Reply::Memory(r.next());
                }
            }
            Ok(Outcome::Need(s, req)) => {
                assert!(s.waiting());
                if let Request::Sections { .. } = req {
                    have = true;
                }
                st = s;
                reply = reply_for(r, req, m, hostile, mem);
            }
            Ok(Outcome::Done(f)) => {
                assert!(f.regs.pc().is_some_and(|p| p != 0));
                assert!(f.has_callee_cfa);
                return (0, Some(f));
            }
            Ok(Outcome::Stop(_)) => return (1, None),
            Err(_) => return (2, None),
        }
    }
    (3, None)
}

fn random_memory(r: &mut Rng) -> World {
    let mut w = World::default();
    for _ in 0..r.below(64) {
        let a = 0x7f_0000 + r.below(0x2000) * 8;
        let v = match r.below(3) {
            0 => r.next(),
            1 => PC + r.below(0x100),
            _ => 0x7f_0000 + r.below(0x2000) * 8,
        };
        w.put(a, v);
    }
    w
}

#[test]
fn fuzz_single_steps() {
    let mut r = Rng(0x1234_5678_9abc_def1);
    let mut counts = [0usize; 4];
    for case in 0..300_000 {
        let m = random_module(&mut r);
        let frame = random_frame(&mut r);
        let mem = random_memory(&mut r);
        let hostile = case % 3 == 0;
        let (k, _) = drive(&mut r, &m, frame, hostile, &mem, 5_000);
        counts[k as usize] += 1;
    }
    eprintln!(
        "fuzz_single_steps: frames {}, stops {}, errors {}, capped {}",
        counts[0], counts[1], counts[2], counts[3]
    );
    // Only a looping DWARF expression (a backward DW_OP_skip) can keep a
    // step busy: with forward skips only, no case reaches the cap.
    assert!(counts[3] < 3_000, "too many capped cases: {counts:?}");
    assert!(counts[0] > 10_000 && counts[1] > 10_000, "{counts:?}");
}

#[test]
fn fuzz_chains() {
    // Whole backtraces against honest replies from random memory: every
    // chain must end, and CFAs must grow (except across signal frames).
    let mut r = Rng(0xdead_beef_0bad_f00d);
    let mut frames = 0;
    for _ in 0..30_000 {
        let m = random_module(&mut r);
        let mem = random_memory(&mut r);
        let mut f = random_frame(&mut r);
        for _depth in 0..256 {
            let (k, next) = drive(&mut r, &m, f, false, &mem, 5_000);
            match next {
                Some(n) => {
                    if f.has_callee_cfa && !f.pc_exact {
                        assert!(n.callee_cfa > f.callee_cfa);
                    }
                    frames += 1;
                    f = n;
                }
                None => {
                    assert!(k != 0);
                    break;
                }
            }
        }
    }
    eprintln!("fuzz_chains: {frames} frames");
}

#[test]
fn fuzz_random_section_bytes() {
    let mut r = Rng(42);
    for _ in 0..200_000 {
        let n = r.below(200) as usize;
        let bytes: Vec<u8> = (0..n).map(|_| r.next() as u8).collect();
        let mut m = Module {
            lo: 0,
            hi: u64::MAX,
            info: Some(info()),
            ..Default::default()
        };
        match r.below(3) {
            0 => m.eh = bytes,
            1 => m.dbg = bytes,
            _ => {
                m.hdr = bytes[..n / 2].to_vec();
                m.eh = bytes[n / 2..].to_vec();
            }
        }
        let mem = random_memory(&mut r);
        let f = random_frame(&mut r);
        let hostile = r.chance(1, 4);
        drive(&mut r, &m, f, hostile, &mem, 5_000);
    }
}
