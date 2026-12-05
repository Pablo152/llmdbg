//! Fixed-seed fuzzing: views over random memory and hostile replies,
//! rendering of every fixture type with random memory, configurations,
//! resume paths, budgets and hostile replies, corrupted and random
//! libstdc++-like DWARF, and recognition over compiled programs (also with
//! their DWARF corrupted). Every run must end without a panic, within a
//! bound of steps, under its budget, with ASCII text.

#![allow(non_upper_case_globals, clippy::too_many_arguments)]

mod common;

use common::stdlib::*;
use common::*;
use ldb_cxx::consts::*;
use ldb_cxx::view::{self, Event, Got};
use ldb_cxx::{recognize, Dies, Shape};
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

fn dies_of(ctx: Ctx<'_>) -> Dies<'_> {
    Dies {
        unit: ctx.unit,
        str: ctx.str,
        line_str: ctx.line_str,
        str_offsets: ctx.str_offsets,
        sup_str: ctx.sup_str,
        str_offsets_base: ctx.str_offsets_base,
        addr_refs_local: true,
    }
}

/// The shapes of the fixture types that are recognised.
fn shapes(b: &Built) -> Vec<(&'static str, Shape)> {
    let d = dies_of(b.ctx(0, &[]));
    TYPES
        .iter()
        .filter_map(|l| {
            let s = recognize(d, b.off(l) as usize).unwrap();
            (s.kind != KIND_NONE).then_some((*l, s))
        })
        .collect()
}

/// A memory image: the object region at 0x10000 and a heap at 0x20000,
/// random bytes with planted pointers into the heap (and to the object's
/// header region), so traversals go somewhere.
struct Image {
    obj: Vec<u8>,
    heap: Vec<u8>,
}

/// Valid memory for a value of fixture type `label` (where a builder
/// exists), then up to four words overwritten with zeros, junk, pointers
/// into the heap or the object, or neighbouring values.
fn corrupted(r: &mut Rng, label: &str) -> Image {
    let mut h = Heap::new();
    let top = [4, 40, 300][r.below(3) as usize];
    let n = r.below(top);
    let ints: Vec<u32> = (0..n as u32).map(|i| i.wrapping_mul(7)).collect();
    let obj = match label {
        "vi" => vec_of(&mut h, &ints, n + r.below(8)),
        "str" | "sv" => {
            let s: Vec<u8> = (0..n.min(60)).map(|i| b'a' + (i % 26) as u8).collect();
            str_obj(&mut h, &s)
        }
        "li" => list_obj(&mut h, &ints),
        "dq" => deque_obj(&mut h, n, r.below(128)),
        "map" | "mmap" => tree_obj(&mut h, &(0..n as u32).collect::<Vec<_>>(), true),
        "set" | "mset" => tree_obj(&mut h, &(0..n as u32).collect::<Vec<_>>(), false),
        "fl" | "um" | "us" => chain(&mut h, n, label == "fl"),
        _ => (0..64).map(|_| r.next() as u8).collect(),
    };
    let mut img = Image { obj, heap: h.img };
    if img.heap.is_empty() {
        img.heap = vec![0; 64];
    }
    for _ in 0..r.below(5) {
        let in_obj = r.chance(30) || img.heap.len() < 16;
        let len = if in_obj { img.obj.len() } else { img.heap.len() };
        if len < 8 {
            continue;
        }
        let at = 8 * r.below(len as u64 / 8) as usize;
        let old = u64::from_le_bytes(if in_obj { &img.obj } else { &img.heap }[at..at + 8].try_into().unwrap());
        let v = match r.below(7) {
            0 => 0,
            1 => r.next(),
            2 => HEAP + 8 * r.below(img.heap.len() as u64 / 8 + 1),
            3 => OBJ + 8 * r.below(6),
            4 => old.wrapping_add(8),
            5 => old.wrapping_sub(48),
            _ => old ^ (1 << r.below(64)),
        };
        let b = if in_obj { &mut img.obj } else { &mut img.heap };
        b[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }
    img
}

/// A singly linked chain of `n` nodes (forward_list nodes: value at 8; hash
/// nodes: a pair at 8), as the object of a forward_list or hash table.
fn chain(h: &mut Heap, n: u64, flist: bool) -> Vec<u8> {
    let nodes: Vec<u64> = (0..n).map(|_| h.alloc(24)).collect();
    for (i, a) in nodes.iter().enumerate() {
        h.w64(*a, nodes.get(i + 1).copied().unwrap_or(0));
        h.w32(a + 8, i as u32);
        h.w32(a + 12, 10 * i as u32);
    }
    let first = nodes.first().copied().unwrap_or(0);
    if flist {
        words(&[first])
    } else {
        words(&[0, 1, first, n, 0, 0, 0])
    }
}

fn image(r: &mut Rng, heap_len: usize) -> Image {
    let mut obj: Vec<u8> = (0..256).map(|_| r.next() as u8).collect();
    let mut heap: Vec<u8> = (0..heap_len).map(|_| r.next() as u8).collect();
    let plant = |r: &mut Rng, b: &mut Vec<u8>| {
        let n = b.len() / 8;
        for k in 0..n {
            let v = match r.below(10) {
                0..=4 => HEAP + 8 * r.below(heap_len as u64 / 8),
                5 => OBJ + 8 * r.below(8),
                6 => 0,
                7 => r.below(64),
                _ => continue,
            };
            b[8 * k..8 * k + 8].copy_from_slice(&v.to_le_bytes());
        }
    };
    plant(r, &mut obj);
    plant(r, &mut heap);
    // Plausible sizes now and then.
    for k in 0..obj.len() / 8 {
        if r.chance(15) {
            obj[8 * k..8 * k + 8].copy_from_slice(&r.below(50).to_le_bytes());
        }
    }
    Image { obj, heap }
}

impl Image {
    fn read(&self, addr: u64, n: usize) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..n {
            let a = addr.checked_add(i as u64)?;
            let b = if a >= OBJ && a - OBJ < self.obj.len() as u64 {
                self.obj[(a - OBJ) as usize]
            } else if a >= HEAP && a - HEAP < self.heap.len() as u64 {
                self.heap[(a - HEAP) as usize]
            } else {
                return None;
            };
            v |= (b as u64) << (8 * i);
        }
        Some(v)
    }
    fn mem(&self) -> Mem {
        let mut m = Mem::with(OBJ, &self.obj);
        m.add(HEAP, &self.heap);
        m
    }
}

/// Drives a view to its end; returns the number of steps and children.
fn drive_view(
    v0: view::View,
    img: &Image,
    r: &mut Rng,
    hostile: u64,
    cap: u64,
) -> (u64, u64, bool) {
    let mut v = v0;
    let mut got = Got::Nothing;
    let mut children = 0u64;
    let mut summary = false;
    let mut last_index = 0u64;
    for n in 0..cap {
        let (w, e) = view::step(v, got);
        assert!(w.index >= last_index, "the index never goes back");
        last_index = w.index;
        v = w;
        got = Got::Nothing;
        match e {
            Event::Read { addr, size, direct } => {
                assert!(matches!(size, 1 | 2 | 4 | 8));
                let honest = if direct { None } else { img.read(addr, size as usize) };
                got = if r.chance(hostile) {
                    match r.below(4) {
                        0 => Got::Unreadable,
                        1 => Got::Nothing,
                        2 => Got::Value(HEAP + 8 * r.below(64)),
                        _ => Got::Value(r.next()),
                    }
                } else {
                    match honest {
                        Some(x) => Got::Value(x),
                        None => Got::Unreadable,
                    }
                };
            }
            Event::Summary => {
                assert!(!summary, "one summary");
                summary = true;
            }
            Event::Child { .. } => {
                assert!(summary, "children after the summary");
                children += 1;
            }
            Event::End | Event::Bad { .. } => {
                // A finished view stays finished.
                let (w2, e2) = view::step(v, Got::Nothing);
                assert!(matches!(e2, Event::End | Event::Bad { .. }));
                assert_eq!(w2.index, v.index);
                return (n, children, true);
            }
        }
    }
    (cap, children, false)
}

#[test]
fn views_over_random_memory() {
    let b = fixtures();
    let sh = shapes(&b);
    assert!(sh.len() >= 26, "every fixture kind is recognised: {}", sh.len());
    let mut r = Rng(0x5eed_cafe);
    let mut ended = 0;
    let mut max_steps = 0;
    for round in 0..4000 {
        let (label, s) = sh[round % sh.len()];
        let img = if r.chance(50) {
            corrupted(&mut r, label)
        } else {
            let len = [256, 4096, 65536][r.below(3) as usize];
            image(&mut r, len)
        };
        let es = [0u64, 1, 2, 4, 8, 12, 16, 24, 600][r.below(9) as usize];
        let skip = [0u64, 1, 3, 100, 1 << 40][r.below(5) as usize];
        let v = view::new(s.kind, s.lay, OBJ, false, es, skip);
        // Deterministic memory: every traversal ends (a cycle is found by
        // Brent's algorithm, the rest by the size, links and fuel).
        let (n, _, done) = drive_view(v, &img, &mut r, 0, 2_000_000);
        assert!(done, "a view over fixed memory ends (kind {})", s.kind);
        ended += 1;
        max_steps = max_steps.max(n);
    }
    eprintln!("views: {ended} ended, at most {max_steps} steps");
}

#[test]
fn views_with_hostile_replies() {
    let b = fixtures();
    let sh = shapes(&b);
    let mut r = Rng(0xbad_5eed);
    for round in 0..3000 {
        let (_, s) = sh[round % sh.len()];
        let img = image(&mut r, 4096);
        let direct = r.chance(10);
        let v = view::new(s.kind, s.lay, OBJ, direct, r.below(40), r.below(5));
        // Replies that need not be consistent: no panic; the fuel bounds
        // the rest (not run to the end here).
        drive_view(v, &img, &mut r, 30, 20_000);
    }
    // Views with arbitrary field values (as a proof must take them).
    for _ in 0..20000 {
        let (_, s) = sh[r.below(sh.len() as u64) as usize];
        let mut v = view::new(s.kind, s.lay, r.next(), r.chance(50), r.next() % 64, r.next());
        v.phase = r.below(24) as u8;
        v.index = r.next();
        v.len = r.next();
        v.has_len = r.chance(50);
        v.cur = r.next();
        v.visits = [0, ldb_cxx::consts::MAX_VISITS - 1, ldb_cxx::consts::MAX_VISITS, u64::MAX][r.below(4) as usize];
        v.walk = r.next() as u32;
        v.lam = r.next();
        v.power = r.next();
        for k in 0..NF {
            v.f[k] = r.next();
        }
        v.pend = r.chance(30);
        let got = match r.below(3) {
            0 => Got::Nothing,
            1 => Got::Unreadable,
            _ => Got::Value(r.next()),
        };
        let _ = view::step(v, got);
    }
}

/// The fuel and walk limits, reached directly.
#[test]
fn view_limits() {
    let b = fixtures();
    let sh = shapes(&b);
    let (_, list) = *sh.iter().find(|(l, _)| *l == "li").unwrap();
    let (_, set) = *sh.iter().find(|(l, _)| *l == "set").unwrap();
    // A list at its last allowed node visit.
    let mut v = view::new(KIND_LIST, list.lay, OBJ, false, 0, 0);
    v.f = [HEAP, 1000, 0, 0, 0, 0, 0, 0, 0, 0];
    let (w, e) = view::step(v, Got::Nothing); // field 0
    assert!(matches!(e, Event::Read { .. }));
    let (w, _) = view::step(w, Got::Value(HEAP));
    let (w, e) = view::step(w, Got::Value(1000));
    assert!(matches!(e, Event::Summary));
    let mut w = w;
    w.visits = MAX_VISITS;
    w.index = 1;
    let (_, e) = view::step(w, Got::Nothing);
    assert!(matches!(e, Event::Bad { what: PR_LIMIT, .. }), "{e:?}");
    // A tree whose left links go down forever (fresh addresses each time).
    let mut v = view::new(KIND_SET, set.lay, OBJ, false, 0, 0);
    let mut next = HEAP;
    let mut got = Got::Nothing;
    let mut depth_seen = false;
    for _ in 0..10_000 {
        let (w, e) = view::step(v, got);
        v = w;
        got = match e {
            Event::Read { addr, .. } => {
                // Fields: leftmost, count; then every link is a new node.
                if addr == OBJ + 40 {
                    Got::Value(5)
                } else {
                    next += 64;
                    Got::Value(next)
                }
            }
            Event::Bad { what, .. } => {
                depth_seen = what == PR_DEPTH;
                break;
            }
            _ => Got::Nothing,
        };
    }
    assert!(depth_seen, "a walk deeper than a red-black tree is corruption");
    // A long cycle far from the start is found within a few times its
    // length (Brent).
    let mut v = view::new(KIND_FLIST, sh.iter().find(|(l, _)| *l == "fl").unwrap().1.lay, OBJ, false, 0, 0);
    let mut got = Got::Nothing;
    let mut steps = 0;
    let node = |k: u64| HEAP + 16 * k;
    loop {
        steps += 1;
        assert!(steps < 100_000);
        let (w, e) = view::step(v, got);
        v = w;
        got = match e {
            Event::Read { addr, .. } if addr == OBJ => Got::Value(node(0)),
            Event::Read { addr, .. } => {
                // Node k links to k + 1 up to 2000, then back to 1000.
                let k = (addr - HEAP) / 16;
                Got::Value(if k == 2000 { node(1000) } else { node(k + 1) })
            }
            Event::Bad { what, .. } => {
                assert_eq!(what, PR_CYCLE);
                break;
            }
            Event::End => panic!("a cycle is not an end"),
            _ => Got::Nothing,
        };
    }
    assert!(v.index < 6000, "found after {} nodes", v.index);
}

// ---------------------------------------------------------------------------
// Rendering

fn rand_config(r: &mut Rng) -> Config {
    let mut c = Config::DEFAULT;
    c.max_depth = r.below(9) as u8;
    c.max_elements = r.below(20) as u32;
    c.max_string = r.below(30) as u32;
    c.follow_char_ptr = r.chance(50);
    c.structured = r.chance(30);
    c.indent = r.below(12) as u8;
    c.pointer_types = r.below(4) as u8;
    c.c_tags = r.chance(50);
    c.repeats = r.below(5) as u32;
    c.containers = r.chance(95);
    c
}

fn ascii(s: &[u8]) -> bool {
    s.iter().all(|&c| c == b'\n' || (0x20..0x7f).contains(&c))
}

/// Runs one rendering with replies that are hostile with probability
/// `hostile` percent; checks the budget and the text.
fn drive(
    b: &Built,
    info: &[u8],
    abbrev: &[u8],
    root: Root,
    cfg: Config,
    budget: usize,
    img: &Image,
    r: &mut Rng,
    hostile: u64,
) -> Result<u64, Error> {
    let ctx_of = |u: usize| -> Ctx<'_> {
        let h = b.headers[u];
        let unit = Unit::new(info, h, Abbrevs::unindexed(abbrev, h.abbrev_offset as usize))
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
            direct: &img.obj,
        }
    };
    let mem = img.mem();
    let mut out = vec![0u8; budget + r.below(3) as usize];
    let mut st = start(ctx_of(0), root, cfg, budget, out.len())?;
    let mut reply = Reply::None;
    let mut honest = true;
    for n in 0..400_000u64 {
        match step(ctx_of(0), st, reply, &mut out) {
            Ok(Outcome::Continue(s)) => {
                st = s;
                reply = Reply::None;
            }
            Ok(Outcome::Need(s, q)) => {
                st = s;
                let lie = r.chance(hostile);
                if lie {
                    honest = false;
                }
                reply = match q {
                    Request::Memory { addr, size } => {
                        if lie {
                            match r.below(3) {
                                0 => Reply::Memory {
                                    data: [0xa5; WINDOW],
                                    len: (WINDOW + 1) as u32,
                                },
                                1 => Reply::Unit,
                                _ => Reply::None,
                            }
                        } else if r.chance(3) {
                            Reply::Unavailable
                        } else {
                            match mem.reply(addr, size) {
                                Reply::Memory { data, len } if r.chance(10) => Reply::Memory {
                                    data,
                                    len: r.below(len as u64 + 1) as u32,
                                },
                                other => other,
                            }
                        }
                    }
                    _ => {
                        if lie {
                            Reply::Memory { data: [0; WINDOW], len: 1 }
                        } else {
                            Reply::Unavailable
                        }
                    }
                };
            }
            Ok(Outcome::Done(sum)) => {
                assert!(sum.len <= budget, "{} > {budget}", sum.len);
                assert!(ascii(&out[..sum.len]), "{:?}", String::from_utf8_lossy(&out[..sum.len]));
                if std::env::var("LDB_CXX_FUZZ_SHOW").is_ok() {
                    eprintln!("{}", String::from_utf8_lossy(&out[..sum.len]));
                }
                return Ok(n);
            }
            Err(e) => {
                assert!(
                    matches!(e, Error::UnexpectedReply | Error::WrongUnit | Error::BadReply),
                    "error {e:?} not caused by a reply"
                );
                assert!(!honest, "protocol error {e:?} with honest replies");
                return Err(e);
            }
        }
    }
    panic!("no end after 400000 steps");
}

fn rand_root(b: &Built, r: &mut Rng) -> (Root, &'static str) {
    let l = TYPES[r.below(TYPES.len() as u64) as usize];
    let direct = r.chance(10);
    let loc = if direct { Loc::direct() } else { Loc::memory(OBJ) };
    let mut root = Root::new(TypeRef::Info(b.off(l)), loc);
    if r.chance(30) {
        root.path_len = r.below(4) as usize;
        for k in 0..root.path_len {
            root.path[k] = [0, 1, 2, 3, 7, 100, 1 << 20, u64::MAX][r.below(8) as usize];
        }
    }
    if r.chance(5) {
        root.count = 1 + r.below(3);
    }
    (root, l)
}

#[test]
fn render_random_memory() {
    let b = fixtures();
    let mut r = Rng(0x1234_5678);
    let mut max_steps = 0;
    let mut errors = 0;
    for _ in 0..4000 {
        let (root, label) = rand_root(&b, &mut r);
        let img = if r.chance(60) {
            corrupted(&mut r, label)
        } else {
            let len = [512, 8192][r.below(2) as usize];
            image(&mut r, len)
        };
        let cfg = rand_config(&mut r);
        let budget = [0usize, 2, 5, 40, 300, 4000][r.below(6) as usize];
        let hostile = [0, 0, 5, 30][r.below(4) as usize];
        match drive(&b, &b.info, &b.abbrev, root, cfg, budget, &img, &mut r, hostile) {
            Ok(n) => max_steps = max_steps.max(n),
            Err(_) => errors += 1,
        }
    }
    eprintln!("render: at most {max_steps} steps, {errors} protocol errors from hostile replies");
}

#[test]
fn render_corrupted_dwarf() {
    let b = fixtures();
    let mut r = Rng(0xd1ce);
    for _ in 0..500 {
        let mut info = b.info.clone();
        let mut abbrev = b.abbrev.clone();
        let flips = 1 + r.below(8);
        for _ in 0..flips {
            if r.chance(80) {
                // Past the unit header.
                let i = 11 + r.below(info.len() as u64 - 11) as usize;
                info[i] = r.next() as u8;
            } else {
                let i = r.below(abbrev.len() as u64) as usize;
                abbrev[i] = r.next() as u8;
            }
        }
        let img = image(&mut r, 2048);
        let (root, _) = rand_root(&b, &mut r);
        let cfg = rand_config(&mut r);
        let _ = drive(&b, &info, &abbrev, root, cfg, 2000, &img, &mut r, 0);
        // The recogniser on its own, at every fixture type.
        let h = b.headers[0];
        if let Ok(unit) = Unit::new(&info, h, Abbrevs::unindexed(&abbrev, h.abbrev_offset as usize)) {
            let d = Dies {
                unit,
                str: &b.str,
                line_str: &[],
                str_offsets: &[],
                sup_str: &[],
                str_offsets_base: 0,
                addr_refs_local: true,
            };
            for l in TYPES {
                let _ = recognize(d, b.off(l) as usize);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Random libstdc++-like types

const NAMES: [&str; 14] = [
    "vector<int>", "vector<bool, x>", "basic_string<char>", "list<int>", "map<int, int>",
    "unordered_set<int>", "deque<int>", "unique_ptr<int>", "shared_ptr<int>", "optional<int>",
    "tuple<int>", "variant<int>", "atomic<int>", "pair<int, int>",
];
const MEMBERS: [&str; 24] = [
    "_M_impl", "_M_start", "_M_finish", "_M_end_of_storage", "_M_p", "_M_offset", "_M_node",
    "_M_next", "_M_size", "_M_t", "_M_header", "_M_left", "_M_right", "_M_parent",
    "_M_node_count", "_M_h", "_M_before_begin", "_M_nxt", "_M_element_count", "_M_storage",
    "_M_head_impl", "_M_payload", "_M_engaged", "first",
];
const LABELS: [&str; 16] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "r13", "r14",
    "r15",
];

fn rand_type(r: &mut Rng, i: usize) -> D {
    let refl = |r: &mut Rng| LABELS[r.below(LABELS.len() as u64) as usize];
    let tag = match r.below(8) {
        0..=3 => DW_TAG_class_type,
        4 => DW_TAG_pointer_type,
        5 => DW_TAG_typedef,
        6 => DW_TAG_base_type,
        _ => DW_TAG_union_type,
    };
    let mut t = d(tag).l(LABELS[i]);
    if tag == DW_TAG_base_type {
        return t
            .name("long unsigned int")
            .size([1, 4, 8][r.below(3) as usize])
            .a(DW_AT_encoding, V::U(DW_ATE_unsigned as u64));
    }
    if tag == DW_TAG_pointer_type || tag == DW_TAG_typedef {
        let t2 = if tag == DW_TAG_pointer_type { t.size(8) } else { t.name("pointer") };
        return t2.ty(refl(r));
    }
    t = t
        .name(NAMES[r.below(NAMES.len() as u64) as usize])
        .size(r.below(64));
    for _ in 0..r.below(7) {
        let k = match r.below(6) {
            0 => d(DW_TAG_inheritance)
                .ty(refl(r))
                .a(DW_AT_data_member_location, V::U(8 * r.below(4))),
            1 => d(DW_TAG_template_type_parameter).name("_Tp").ty(refl(r)),
            2 => d(DW_TAG_template_value_parameter)
                .name("_Nm")
                .ty(refl(r))
                .a(DW_AT_const_value, V::U(r.below(5))),
            3 => d(DW_TAG_member).ty(refl(r)).a(DW_AT_data_member_location, V::U(0)),
            _ => member(MEMBERS[r.below(MEMBERS.len() as u64) as usize], refl(r), 8 * r.below(6)),
        };
        t = t.k(k);
    }
    t
}

#[test]
fn random_libstdcxx_like_types() {
    let mut r = Rng(0xfeed);
    let mut recognised = 0;
    for _ in 0..500 {
        let dies: Vec<D> = (0..LABELS.len()).map(|i| rand_type(&mut r, i)).collect();
        let b = build(&[cu(dies)]);
        let d = dies_of(b.ctx(0, &[]));
        for l in LABELS {
            if let Ok(s) = recognize(d, b.off(l) as usize) {
                if s.kind != KIND_NONE {
                    recognised += 1;
                }
            }
        }
        for _ in 0..3 {
            let img = image(&mut r, 1024);
            let l = LABELS[r.below(LABELS.len() as u64) as usize];
            let root = Root::new(TypeRef::Info(b.off(l)), Loc::memory(OBJ));
            let cfg = rand_config(&mut r);
            let _ = drive(&b, &b.info, &b.abbrev, root, cfg, 1500, &img, &mut r, 0);
        }
    }
    eprintln!("random types: {recognised} recognised");
}
