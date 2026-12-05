//! Fixed-seed fuzzing: random and corrupted type DIEs, random memory,
//! hostile replies, random budgets and limits. The renderer must never
//! panic, must end within a bounded number of steps, must never write past
//! the budget, and may only fail with a protocol error caused by a bad
//! reply.

#![allow(
    clippy::too_many_arguments,
    clippy::byte_char_slices,
    clippy::type_complexity
)]
#![allow(non_upper_case_globals)]

mod common;

use common::*;
use ldb_dwarf::consts::*;
use ldb_dwarf::{Abbrevs, Unit};
use ldb_fmt::consts::*;
use ldb_fmt::{start, step, Config, Ctx, Error, Loc, Outcome, Reply, Request, Root, TypeRef};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

const LABELS: [&str; 24] = [
    "t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9", "t10", "t11", "t12", "t13", "t14",
    "t15", "t16", "t17", "t18", "t19", "t20", "t21", "t22", "t23",
];
const NAMES: [&str; 6] = ["a", "b", "node", "wchar_t", "char16_t", "__float128"];

const TYPE_TAGS: [u64; 18] = [
    DW_TAG_base_type,
    DW_TAG_base_type,
    DW_TAG_base_type,
    DW_TAG_pointer_type,
    DW_TAG_reference_type,
    DW_TAG_rvalue_reference_type,
    DW_TAG_structure_type,
    DW_TAG_union_type,
    DW_TAG_class_type,
    DW_TAG_array_type,
    DW_TAG_enumeration_type,
    DW_TAG_typedef,
    DW_TAG_const_type,
    DW_TAG_volatile_type,
    DW_TAG_subroutine_type,
    DW_TAG_ptr_to_member_type,
    DW_TAG_unspecified_type,
    DW_TAG_string_type,
];

fn rand_ref(r: &mut Rng, n: usize) -> V {
    match r.below(10) {
        0 => V::RefAddr(LABELS[r.below(n as u64) as usize]),
        1 => V::Sig(r.below(4)),
        2 => V::Raw(
            DW_FORM_ref4,
            (r.next() as u32 % 4096).to_le_bytes().to_vec(),
        ),
        3 => V::U(r.below(64)),
        _ => V::Ref(LABELS[r.below(n as u64) as usize]),
    }
}

fn rand_const(r: &mut Rng) -> V {
    match r.below(8) {
        0 => V::S(-(r.below(1000) as i64)),
        1 => V::D(r.next(), [1u8, 2, 4, 8][r.below(4) as usize]),
        2 => V::Block((0..r.below(6)).map(|_| r.next() as u8).collect()),
        3 => V::Expr(vec![0x23, r.below(64) as u8]),
        4 => V::U(u64::MAX - r.below(3)),
        _ => V::U(r.below(40)),
    }
}

fn rand_member(r: &mut Rng, n: usize) -> D {
    let tag = match r.below(6) {
        0 => DW_TAG_inheritance,
        1 => DW_TAG_subprogram,
        _ => DW_TAG_member,
    };
    let mut m = d(tag).a(DW_AT_type, rand_ref(r, n));
    if r.chance(70) {
        m = m.name(NAMES[r.below(NAMES.len() as u64) as usize]);
    }
    if r.chance(80) {
        m = m.a(DW_AT_data_member_location, rand_const(r));
    }
    if r.chance(20) {
        m = m.a(DW_AT_bit_size, V::U(r.below(70)));
        if r.chance(50) {
            m = m.a(DW_AT_data_bit_offset, V::U(r.below(200)));
        } else {
            m = m.a(DW_AT_bit_offset, V::U(r.below(64))).size(r.below(10));
        }
    }
    if r.chance(5) {
        m = m.a(DW_AT_declaration, V::Flag);
    }
    m
}

fn rand_type(r: &mut Rng, i: usize, n: usize) -> D {
    let tag = TYPE_TAGS[r.below(TYPE_TAGS.len() as u64) as usize];
    let mut t = d(tag).l(LABELS[i]);
    if r.chance(60) {
        t = t.name(NAMES[r.below(NAMES.len() as u64) as usize]);
    }
    if r.chance(80) {
        t = t.a(
            DW_AT_byte_size,
            if r.chance(90) {
                V::U([0u64, 1, 2, 4, 8, 10, 12, 16, 32, 100][r.below(10) as usize])
            } else {
                rand_const(r)
            },
        );
    }
    if tag == DW_TAG_base_type || r.chance(5) {
        t = t.a(DW_AT_encoding, V::U(r.below(0x14)));
    }
    if tag != DW_TAG_base_type && r.chance(85) {
        t = t.a(DW_AT_type, rand_ref(r, n));
    }
    if r.chance(5) {
        t = t.a(DW_AT_declaration, V::Flag);
        if r.chance(50) {
            t = t.a(DW_AT_signature, V::Sig(r.below(4)));
        }
    }
    let kids = r.below(5);
    for _ in 0..kids {
        let k = match tag {
            DW_TAG_structure_type | DW_TAG_union_type | DW_TAG_class_type => rand_member(r, n),
            DW_TAG_array_type => {
                let mut s = d(if r.chance(90) {
                    DW_TAG_subrange_type
                } else {
                    DW_TAG_enumeration_type
                });
                match r.below(4) {
                    0 => s = s.a(DW_AT_count, rand_const(r)),
                    1 => {
                        s = s
                            .a(DW_AT_upper_bound, rand_const(r))
                            .a(DW_AT_lower_bound, rand_const(r))
                    }
                    2 => s = s.a(DW_AT_upper_bound, rand_const(r)),
                    _ => {}
                }
                s
            }
            DW_TAG_enumeration_type => d(DW_TAG_enumerator)
                .name(NAMES[r.below(6) as usize])
                .a(DW_AT_const_value, rand_const(r)),
            DW_TAG_subroutine_type => {
                if r.chance(80) {
                    d(DW_TAG_formal_parameter).a(DW_AT_type, rand_ref(r, n))
                } else {
                    d(DW_TAG_unspecified_parameters)
                }
            }
            _ => d(DW_TAG_member).a(DW_AT_type, rand_ref(r, n)),
        };
        t = t.k(k);
    }
    if tag == DW_TAG_ptr_to_member_type {
        t = t.a(DW_AT_containing_type, rand_ref(r, n));
    }
    t
}

fn rand_config(r: &mut Rng) -> Config {
    let mut c = Config::DEFAULT;
    c.max_depth = r.below(10) as u8;
    c.max_elements = r.below(20) as u32;
    c.max_string = r.below(30) as u32;
    c.follow_char_ptr = r.chance(50);
    c.structured = r.chance(30);
    c.indent = r.below(12) as u8;
    c.pointer_types = r.below(4) as u8;
    c.c_tags = r.chance(50);
    c.repeats = r.below(5) as u32;
    c
}

fn ascii(s: &[u8]) -> bool {
    s.iter().all(|&c| c == b'\n' || (0x20..0x7f).contains(&c))
}

/// Runs one rendering with replies that are hostile with probability
/// `hostile` percent.
fn drive(
    b: &Built,
    info: &[u8],
    abbrev: &[u8],
    root: Root,
    cfg: Config,
    budget: usize,
    direct: &[u8],
    mem: &[u8],
    r: &mut Rng,
    hostile: u64,
) -> Result<(), Error> {
    let ctx_of = |u: usize| -> Ctx<'_> {
        let h = b.headers[u];
        let unit = Unit::new(
            info,
            h,
            Abbrevs::unindexed(abbrev, h.abbrev_offset as usize),
        )
        .unwrap_or(Unit {
            header: h,
            data: &[],
            abbrevs: Abbrevs::unindexed(abbrev, 0),
        });
        Ctx {
            src: SRC_INFO,
            unit,
            str_offsets_base: 0,
            str: &b.str,
            line_str: &[],
            str_offsets: &[],
            sup_str: &[],
            direct,
        }
    };
    let mut out = vec![0u8; budget + r.below(3) as usize];
    let mut cur = 0usize;
    let mut st = start(ctx_of(cur), root, cfg, budget, out.len())?;
    let mut reply = Reply::None;
    let mut honest = true;
    for _ in 0..200_000 {
        match step(ctx_of(cur), st, reply, &mut out) {
            Ok(Outcome::Continue(s)) => {
                st = s;
                reply = if r.chance(hostile / 4) {
                    honest = false;
                    Reply::Unit
                } else {
                    Reply::None
                };
            }
            Ok(Outcome::Need(s, q)) => {
                st = s;
                let lie = r.chance(hostile);
                if lie {
                    honest = false;
                }
                reply = match q {
                    Request::Memory { addr, size } => {
                        let mut data = [0u8; WINDOW];
                        let base = 0x1000u64;
                        let mut n = 0usize;
                        while n < size as usize && n < WINDOW {
                            let a = addr.wrapping_add(n as u64);
                            if a < base || a - base >= mem.len() as u64 {
                                break;
                            }
                            data[n] = mem[(a - base) as usize];
                            n += 1;
                        }
                        if lie {
                            match r.below(3) {
                                0 => Reply::Memory {
                                    data,
                                    len: (WINDOW + 1 + r.below(10) as usize) as u32,
                                },
                                1 => Reply::Unit,
                                _ => Reply::None,
                            }
                        } else if n == 0 || r.chance(5) {
                            Reply::Unavailable
                        } else {
                            Reply::Memory {
                                data,
                                len: r.below(n as u64 + 1) as u32,
                            }
                        }
                    }
                    _ => {
                        if lie {
                            match r.below(3) {
                                0 => {
                                    cur = r.below(b.headers.len() as u64) as usize;
                                    Reply::Unit
                                }
                                1 => Reply::None,
                                _ => Reply::Memory {
                                    data: [0; WINDOW],
                                    len: 1,
                                },
                            }
                        } else {
                            let to = match q {
                                Request::Unit { offset, .. } => b.unit_at(offset),
                                Request::UnitOf { die, .. } => b.unit_of(die),
                                Request::Signature { sig } => b.type_unit(sig),
                                _ => None,
                            };
                            match to {
                                Some(u) if r.chance(95) => {
                                    cur = u;
                                    Reply::Unit
                                }
                                _ => Reply::Unavailable,
                            }
                        }
                    }
                };
            }
            Ok(Outcome::Done(sum)) => {
                if std::env::var("LDB_FMT_FUZZ_SHOW").is_ok() {
                    eprintln!("{:?}", String::from_utf8_lossy(&out[..sum.len]));
                }
                assert!(sum.len <= budget, "{} > {budget}", sum.len);
                assert!(sum.len <= out.len());
                assert!(
                    ascii(&out[..sum.len]),
                    "{:?}",
                    String::from_utf8_lossy(&out[..sum.len])
                );
                return Ok(());
            }
            Err(e) => {
                assert!(
                    matches!(
                        e,
                        Error::UnexpectedReply | Error::WrongUnit | Error::BadReply
                    ),
                    "error {e:?} not caused by a reply"
                );
                assert!(!honest, "protocol error {e:?} with honest replies");
                return Err(e);
            }
        }
    }
    panic!("no end after 200000 steps");
}

#[test]
fn random_types() {
    let mut r = Rng(0x5eed_f00d_1234_5678);
    let mut done = 0;
    let mut errors = 0;
    for case in 0..6000 {
        let n = 4 + r.below(20) as usize;
        let mut dies: Vec<D> = (0..n).map(|i| rand_type(&mut r, i, n)).collect();
        // Sometimes a second unit and a type unit to refer to.
        let mut units = Vec::new();
        let split = if n > 6 && r.chance(40) { n / 2 } else { n };
        let second: Vec<D> = dies.split_off(split);
        units.push(cu(dies));
        if !second.is_empty() {
            units.push(UnitSpec {
                version: 5,
                type_unit: if r.chance(50) {
                    Some((r.below(4), LABELS[split]))
                } else {
                    None
                },
                dies: second,
            });
        }
        let b = build(&units);
        let mut info = b.info.clone();
        let mut abbrev = b.abbrev.clone();
        // Corrupt some cases.
        if r.chance(30) {
            for _ in 0..1 + r.below(4) {
                let i = r.below(info.len() as u64) as usize;
                info[i] = r.next() as u8;
            }
        }
        if r.chance(15) {
            for _ in 0..1 + r.below(3) {
                let i = r.below(abbrev.len() as u64) as usize;
                abbrev[i] = r.next() as u8;
            }
        }
        let mem: Vec<u8> = (0..256 + r.below(1024))
            .map(|_| if r.chance(30) { 0 } else { r.next() as u8 })
            .collect();
        let direct: Vec<u8> = (0..r.below(64)).map(|_| r.next() as u8).collect();
        for _ in 0..4 {
            let i = r.below(split as u64) as usize;
            let rel = match b.labels.get(LABELS[i]) {
                Some(&o) => (o - b.headers[0].offset) as u64,
                None => continue,
            };
            let ty = match r.below(10) {
                0 => TypeRef::Info(r.below(info.len() as u64 + 10)),
                1 => TypeRef::Sig(r.below(4)),
                _ => TypeRef::Unit(rel),
            };
            let loc = if r.chance(30) {
                Loc::direct()
            } else {
                Loc::memory(0x1000 + r.below(mem.len() as u64 + 16))
            };
            let mut root = Root::new(ty, loc);
            if r.chance(10) {
                root.count = r.below(40);
            }
            if r.chance(5) {
                root.cstr = true;
            }
            if r.chance(15) {
                root.path_len = r.below(MAX_PATH as u64 + 2) as usize;
                for p in root.path.iter_mut() {
                    *p = r.below(6);
                }
            }
            let budget = match r.below(4) {
                0 => r.below(16) as usize,
                1 => r.below(200) as usize,
                _ => r.below(3000) as usize,
            };
            let cfg = rand_config(&mut r);
            let hostile = if case % 3 == 0 { 10 } else { 0 };
            match drive(
                &b, &info, &abbrev, root, cfg, budget, &direct, &mem, &mut r, hostile,
            ) {
                Ok(()) => done += 1,
                Err(Error::BadRoot) => {}
                Err(_) => errors += 1,
            }
        }
    }
    eprintln!("fuzz: {done} renderings completed, {errors} ended by a hostile reply");
    assert!(done > 15000);
}

#[test]
fn random_handles() {
    // The handle parser on random and mutated text.
    let mut r = Rng(42);
    let good = [
        "i4f2@0x7ffd1000",
        "g12@r/1.2",
        "str@0x10",
        "t0@0x1*3/0",
        "a10@r",
    ];
    for _ in 0..50_000 {
        let mut s: Vec<u8> = good[r.below(5) as usize].as_bytes().to_vec();
        for _ in 0..r.below(4) {
            match r.below(3) {
                0 if !s.is_empty() => {
                    let i = r.below(s.len() as u64) as usize;
                    s[i] = b"0123456789abcdefx@/.*#igtar"[r.below(27) as usize];
                }
                1 => s.push(r.next() as u8),
                _ => {
                    if !s.is_empty() {
                        s.remove(r.below(s.len() as u64) as usize);
                    }
                }
            }
        }
        if let Ok(root) = ldb_fmt::handle::parse(&s) {
            let t = ldb_fmt::handle::format(root);
            assert_eq!(
                ldb_fmt::handle::parse(ldb_fmt::out::bytes(&t)).unwrap(),
                root
            );
        }
    }
}
