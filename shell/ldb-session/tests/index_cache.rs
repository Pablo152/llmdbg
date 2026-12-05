//! The symbol index file and its cache: the shell's name hashes equal ldb-symbols' own;
//! a cached index answers exactly as a freshly built one; corruption at any header
//! offset, another binary's build ID, or changed split DWARF files make the entry be
//! rebuilt rather than used; concurrent builders end with one valid file; a build that
//! spills its records to disk writes the same tables as one that keeps them in memory.
//!
//! Needs g++ (skipped without it).

use ldb_session::build;
use ldb_session::cache::{self, Header, HEADER_SIZE};
use ldb_session::elffile::ElfFile;
use ldb_session::index::{self, LoadOpts, SymIndex};
use ldb_symbols::codec::ENTITY_SIZE;
use ldb_symbols::hash::{component_hash, entity_hashes, Tables};
use ldb_symbols::lookup::entity_at;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const SRC: &str = r#"
#include <cstdio>
namespace outer {
namespace inner {
template <typename T> struct Box {
    T v;
    __attribute__((noinline)) T get() const { return v; }
};
__attribute__((noinline)) int twice(int x) { return 2 * x; }
}  // namespace inner
namespace {
__attribute__((noinline)) int hidden(int x) { return x + 1; }
}
static inline int leaf(int x) { return x * 3; }
__attribute__((noinline)) int calls_leaf(int x) { return leaf(x) + 1; }
}  // namespace outer
int counter = 7;
int main(int argc, char **) {
    outer::inner::Box<int> b{argc};
    outer::inner::Box<long> c{argc};
    counter += outer::inner::twice(b.get()) + outer::hidden(argc) + outer::calls_leaf(argc) + (int)c.get();
    std::printf("%d\n", counter);
    return 0;
}
"#;

struct Progs {
    dir: PathBuf,
    plain: PathBuf,
    other: PathBuf,
    split: PathBuf,
    /// Another split build, whose `.dwo` one test rewrites.
    split2: PathBuf,
}

fn progs() -> Option<&'static Progs> {
    static P: OnceLock<Option<Progs>> = OnceLock::new();
    P.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ldb-index-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(dir.join("t.cc"), SRC).ok()?;
        let cc = |out: &str, flags: &[&str]| -> bool {
            Command::new("g++").current_dir(&dir).args(["-g", "-O1", "-Wl,--build-id"]).args(flags).args(["-o", out, "t.cc"]).status().map(|s| s.success()).unwrap_or(false)
        };
        if !(cc("plain", &[]) && cc("other", &["-DOTHER", "-O2"]) && cc("split", &["-gsplit-dwarf"]) && cc("split2", &["-gsplit-dwarf", "-O2"])) {
            eprintln!("g++ cannot build the test program; skipped");
            return None;
        }
        Some(Progs { plain: dir.join("plain"), other: dir.join("other"), split: dir.join("split"), split2: dir.join("split2"), dir })
    })
    .as_ref()
}

fn cache_dir(tag: &str) -> PathBuf {
    let d = progs().unwrap().dir.join(format!("cache-{tag}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn opts(dir: &Path) -> LoadOpts {
    LoadOpts { cache: Some(dir.to_path_buf()), budget: 256 << 20 }
}

fn idx_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "idx")).collect();
    v.sort();
    v
}

fn tmp_files(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".tmp.")).count()
}

/// Answers of a few queries, to compare two indexes of one binary.
fn answers(ix: &SymIndex, elf: &ElfFile) -> Vec<String> {
    let mut out = Vec::new();
    for q in ["twice", "outer::inner::twice", "get", "outer::inner::Box::get", "Box<int>::get", "hidden", "leaf", "main", "counter"] {
        let v: Vec<String> = ix.lookup_function(elf, q).iter().map(|m| format!("{}@{:#x}{}", m.name, m.addr, if m.inlined { "i" } else { "" })).collect();
        out.push(format!("{q}: {v:?} vars {:?}", ix.lookup_variable(elf, q)));
        for m in ix.lookup_function(elf, q) {
            let f = ix.function_at(elf, m.addr).map(|f| f.name);
            let l = ix.line_at(elf, m.addr).map(|l| format!("{}:{}", l.file, l.line));
            let chain: Vec<String> = ix.inline_chain(elf, m.addr).iter().map(|c| c.name.clone()).collect();
            out.push(format!("  {:#x}: {f:?} {l:?} {chain:?} after {:#x}", m.addr, ix.after_prologue(elf, m.addr)));
        }
    }
    for line in 5..30 {
        out.push(format!("t.cc:{line}: {:?}", ix.lines_for(elf, "t.cc", line)));
    }
    out
}

#[test]
fn shell_hashes_equal_core_hashes() {
    let Some(p) = progs() else { return };
    for path in [p.plain.clone(), std::env::current_exe().unwrap()] {
        let elf = ElfFile::load(&path).unwrap();
        let ix = SymIndex::load_with(&elf, &LoadOpts { cache: None, budget: 1 << 30 }).unwrap();
        let t = Tables { entities: ix.table_bytes(cache::T_ENTITIES), sigs: ix.table_bytes(cache::T_SIGS) };
        let ns = index::name_sections(&elf);
        let n = t.entities.len() / ENTITY_SIZE;
        assert!(n > 10, "{}: {n} entities", path.display());
        let mut compared = 0;
        for i in (0..n).step_by((n / 20_000).max(1)) {
            let e = entity_at(t.entities, i).unwrap();
            let core = entity_hashes(t, ns, e).ok();
            let shell = build::entity_hashes_with(t, e, &mut |r| ldb_symbols::name_bytes(ns, r).ok().map(component_hash));
            assert_eq!(core, shell, "{}: entity {i} {e:?}", path.display());
            compared += 1;
        }
        assert!(compared > 10);
    }
}

#[test]
fn cached_index_answers_as_a_fresh_one() {
    let Some(p) = progs() else { return };
    for prog in [&p.plain, &p.split] {
        let dir = cache_dir(&format!("rt-{}", prog.file_name().unwrap().to_string_lossy()));
        let elf = ElfFile::load(prog).unwrap();
        let fresh = SymIndex::load_with(&elf, &LoadOpts { cache: None, budget: 1 << 30 }).unwrap();
        assert_eq!(fresh.cache.status, "built (not cached)");
        let built = SymIndex::load_with(&elf, &opts(&dir)).unwrap();
        assert_eq!(built.cache.status, "built", "{:?}", built.cache);
        let files = idx_files(&dir);
        assert_eq!(files.len(), 1);
        assert_eq!(built.cache.path.as_deref(), Some(files[0].as_path()));
        assert!(files[0].file_name().unwrap().to_string_lossy().starts_with(&cache::hex(elf.build_id.as_deref().unwrap())));
        let loaded = SymIndex::load_with(&elf, &opts(&dir)).unwrap();
        assert_eq!(loaded.cache.status, "loaded");
        loaded.verify().unwrap();
        let a = answers(&fresh, &elf);
        assert!(a.iter().any(|l| l.contains("outer::inner::twice@")), "{a:#?}");
        assert!(a.iter().any(|l| l.contains("outer::(anonymous namespace)::hidden@")), "{a:#?}");
        assert_eq!(a, answers(&built, &elf));
        assert_eq!(a, answers(&loaded, &elf));
        // The statistics survive the round trip.
        assert_eq!(loaded.stats.entities, fresh.stats.entities);
        assert_eq!(loaded.stats.split.resolved(), fresh.stats.split.resolved());
        if prog == &p.split {
            assert_eq!(loaded.stats.split.from_dwo, 1);
        }
        // Builds are deterministic: the same tables.
        for id in 1..cache::T_STATS {
            assert_eq!(fresh.table_bytes(id), loaded.table_bytes(id), "table {id}");
        }
        assert_eq!(tmp_files(&dir), 0);
    }
}

#[test]
fn corrupt_headers_are_refused_and_rebuilt() {
    let Some(p) = progs() else { return };
    let dir = cache_dir("corrupt");
    let elf = ElfFile::load(&p.plain).unwrap();
    let ix = SymIndex::load_with(&elf, &opts(&dir)).unwrap();
    let path = ix.cache.path.clone().unwrap();
    let digest = build::plan(&elf).digest;
    drop(ix);
    // Every byte of the header, flipped in a copy: refused on open.
    let copy = dir.join("copy.bin");
    std::fs::copy(&path, &copy).unwrap();
    let f = std::fs::OpenOptions::new().read(true).write(true).open(&copy).unwrap();
    let orig = std::fs::read(&path).unwrap();
    for i in 0..HEADER_SIZE {
        f.write_all_at(&[orig[i] ^ 0x5a], i as u64).unwrap();
        assert!(index::open_file(&copy, &elf, digest).is_err(), "byte {i} flipped: accepted");
        f.write_all_at(&[orig[i]], i as u64).unwrap();
    }
    index::open_file(&copy, &elf, digest).unwrap();
    // Truncated, or a table record broken: refused.
    for cut in [0, 100, HEADER_SIZE as u64, orig.len() as u64 - 1] {
        f.set_len(cut).unwrap();
        assert!(index::open_file(&copy, &elf, digest).is_err(), "cut at {cut}");
    }
    f.set_len(orig.len() as u64).unwrap();
    f.write_all_at(&orig, 0).unwrap();
    let h = Header::decode(&orig, orig.len() as u64).unwrap();
    let t = *h.table(cache::T_ENTITIES).unwrap();
    f.write_all_at(&[0xee], t.offset).unwrap();
    assert!(index::open_file(&copy, &elf, digest).is_err(), "bad first entity accepted");
    // The cache entry itself corrupted: loading rebuilds it.
    let e = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    e.write_all_at(&[orig[200] ^ 1], 200).unwrap();
    drop(e);
    let ix = SymIndex::load_with(&elf, &opts(&dir)).unwrap();
    assert_eq!(ix.cache.status, "rebuilt");
    assert!(ix.cache.reason.as_deref().unwrap_or("").contains("checksum"), "{:?}", ix.cache);
    ix.verify().unwrap();
    assert_eq!(SymIndex::load_with(&elf, &opts(&dir)).unwrap().cache.status, "loaded");
}

#[test]
fn another_build_id_is_refused() {
    let Some(p) = progs() else { return };
    let dir = cache_dir("buildid");
    let a = ElfFile::load(&p.plain).unwrap();
    let b = ElfFile::load(&p.other).unwrap();
    assert_ne!(a.build_id, b.build_id);
    let ia = SymIndex::load_with(&a, &opts(&dir)).unwrap();
    // A's file under B's name.
    let bname = dir.join(cache::entry_name(b.build_id.as_deref().unwrap(), build::plan(&b).digest));
    std::fs::copy(ia.cache.path.as_ref().unwrap(), &bname).unwrap();
    let ib = SymIndex::load_with(&b, &opts(&dir)).unwrap();
    assert_eq!(ib.cache.status, "rebuilt");
    assert_eq!(ib.cache.reason.as_deref(), Some("build ID differs"));
    assert!(!ib.lookup_function(&b, "main").is_empty());
    assert_eq!(SymIndex::load_with(&b, &opts(&dir)).unwrap().cache.status, "loaded");
}

#[test]
fn changed_split_files_make_a_new_entry() {
    let Some(p) = progs() else { return };
    let dir = cache_dir("digest");
    let elf = ElfFile::load(&p.split2).unwrap();
    let first = SymIndex::load_with(&elf, &opts(&dir)).unwrap();
    assert_eq!(first.cache.status, "built");
    assert_eq!(first.stats.split.from_dwo, 1);
    let old = idx_files(&dir);
    // The .dwo rewritten (same bytes, a new inode and time): another digest, a new entry;
    // the old one is removed.
    let dwo = p.dir.join("split2-t.dwo");
    let bytes = std::fs::read(&dwo).unwrap();
    std::fs::remove_file(&dwo).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&dwo, &bytes).unwrap();
    let second = SymIndex::load_with(&elf, &opts(&dir)).unwrap();
    assert_eq!(second.cache.status, "built", "{:?}", second.cache);
    let new = idx_files(&dir);
    assert_eq!(new.len(), 1, "{new:?}");
    assert_ne!(old, new);
    // The old index's view of the file is refused: the stamp differs.
    assert!(first.split.files[0].elf().is_none());
    assert!(second.split.files[0].elf().is_some());
    assert_eq!(answers(&second, &elf), answers(&SymIndex::load_with(&elf, &LoadOpts { cache: None, budget: 1 << 30 }).unwrap(), &elf));
}

#[test]
fn concurrent_builders_leave_one_valid_file() {
    let Some(p) = progs() else { return };
    let dir = cache_dir("concurrent");
    let path = p.plain.clone();
    let hs: Vec<_> = (0..8)
        .map(|_| {
            let (path, dir) = (path.clone(), dir.clone());
            std::thread::spawn(move || {
                let elf = ElfFile::load(&path).unwrap();
                let ix = SymIndex::load_with(&elf, &opts(&dir)).unwrap();
                (ix.cache.status.clone(), answers(&ix, &elf))
            })
        })
        .collect();
    let res: Vec<(String, Vec<String>)> = hs.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(res.iter().filter(|r| r.0 == "built").count(), 1, "{:?}", res.iter().map(|r| &r.0).collect::<Vec<_>>());
    assert!(res.iter().all(|r| r.0 == "built" || r.0 == "loaded"));
    assert!(res.iter().all(|r| r.1 == res[0].1));
    assert_eq!(idx_files(&dir).len(), 1);
    assert_eq!(tmp_files(&dir), 0);
    let elf = ElfFile::load(&path).unwrap();
    SymIndex::load_with(&elf, &opts(&dir)).unwrap().verify().unwrap();
}

#[test]
fn spilled_build_writes_the_same_tables() {
    let Some(_) = progs() else { return };
    let exe = std::env::current_exe().unwrap();
    let elf = ElfFile::load(&exe).unwrap();
    let mem = SymIndex::load_with(&elf, &LoadOpts { cache: None, budget: 1 << 30 }).unwrap();
    let spilled = SymIndex::load_with(&elf, &LoadOpts { cache: None, budget: 1 }).unwrap();
    assert_eq!(mem.stats.spilled_runs, 0);
    assert!(spilled.stats.spilled_runs > 10, "{:?}", spilled.stats);
    for id in 1..cache::T_STATS {
        assert_eq!(mem.table_bytes(id), spilled.table_bytes(id), "table {id}");
    }
    spilled.verify().unwrap();
    // The shell's own tables are sorted too.
    for (id, size) in [(cache::T_INLINE_ORIGIN, 16), (cache::T_TEMPLATES, 16)] {
        let t = spilled.table_bytes(id);
        let keys: Vec<&[u8]> = t.chunks(size).collect();
        let k = |b: &[u8]| (u64::from_le_bytes(b[..8].try_into().unwrap()), b[8], u32::from_le_bytes(b[12..16].try_into().unwrap()), u32::from_le_bytes(b[8..12].try_into().unwrap()));
        assert!(keys.windows(2).all(|w| if id == cache::T_TEMPLATES { (k(w[0]).0, k(w[0]).3) <= (k(w[1]).0, k(w[1]).3) } else { k(w[0]) <= k(w[1]) }), "table {id} unsorted");
    }
}
