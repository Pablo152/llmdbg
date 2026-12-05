//! The symbol index of one ELF file (with its split DWARF), read in place from an index
//! file (`cache`) that `build` writes, and the queries the session needs: address ->
//! function, inlined-call chain and line; name -> addresses; file:line -> addresses.
//!
//! All addresses here are link-time addresses; the caller adds the module's load bias.
//! DIE and unit offsets in records are virtual for split units (`dwo`); `UnitIdx` gives
//! a unit's reader in its own (local) offsets, with the sections of its `.dwo` file.

use crate::build::{self, BuildStats};
use crate::cache::{self, Header};
use crate::dwo::{self, NameAt, SplitMap, NO_SKELETON};
use crate::elffile::ElfFile;
use ldb_dwarf::abbrev::{index_table, scan_table};
use ldb_dwarf::unit::{type_unit_header_at, unit_header_at};
use ldb_dwarf::{Abbrevs, Sections, Unit, UnitBases};
use ldb_line::LineProgram;
use ldb_symbols::attrs::Resolver;
use ldb_symbols::codec::*;
use ldb_symbols::hash::{naming_entity, Tables};
use ldb_symbols::lookup::*;
use ldb_symbols::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Records scanned back from a lookup position before giving up.
const MAX_SCAN: usize = 4096;
const STT_FUNC: u8 = 2;
const STT_GNU_IFUNC: u8 = 10;

/// How the index was built and what it holds.
pub type IndexStats = BuildStats;

/// Where the index came from.
#[derive(Clone, Debug, Default)]
pub struct CacheInfo {
    /// `loaded`, `built`, `rebuilt` (a cache entry was refused), `built (not cached)`.
    pub status: String,
    /// Why an entry was refused or not written.
    pub reason: Option<String>,
    pub path: Option<PathBuf>,
    pub bytes: u64,
    /// Time to plan (find the split files), and to open or build in all.
    pub ms_plan: u128,
    pub ms: u128,
}

/// Where the index cache is and how much memory a build may hold.
#[derive(Clone, Debug)]
pub struct LoadOpts {
    /// `None`: no cache (build into an unlinked temporary file).
    pub cache: Option<PathBuf>,
    /// Bytes of records held while building before spilling to disk.
    pub budget: usize,
}

impl LoadOpts {
    /// From `LDB_INDEX_CACHE` and `LDB_INDEX_MEM_MB`.
    pub fn from_env() -> LoadOpts {
        LoadOpts { cache: cache::cache_dir(), budget: build::mem_budget() }
    }
}

/// A line-table row, resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineLoc {
    /// The file as shown: relative to the unit's compilation directory when inside it.
    pub file: String,
    /// The full path (compilation directory joined).
    pub path: String,
    pub line: u64,
    pub column: u64,
}

/// A unit's DIE reader, if the unit could be read.
type CachedUnit = Option<Arc<UnitIdx>>;

/// A file of a line program: (display name, full path), if it resolves.
type FileName = Option<(String, String)>;

/// What covers an address: a DWARF function or an ELF symbol.
#[derive(Clone, Debug)]
pub struct FuncHit {
    pub name: String,
    /// Start of the range containing the address (for DWARF) or of the symbol.
    pub low: u64,
    /// The DWARF function: DIE, unit and section kind.
    pub die: Option<(u64, u64, u8)>,
    /// An ELF data symbol (object or TLS), not code.
    pub data: bool,
}

/// One frame of an inline chain at an address, innermost first.
#[derive(Clone, Debug)]
pub struct InlineLevel {
    /// Name of the function running at this level.
    pub name: String,
    /// For an inlined call: where it was called from in the next outer level.
    pub call: Option<LineLoc>,
    pub inlined: bool,
    pub low: u64,
    pub die: u64,
}

/// A function found by name.
#[derive(Clone, Debug)]
pub struct NameMatch {
    pub name: String,
    pub addr: u64,
    /// An inlined copy (its first address), not a callable function.
    pub inlined: bool,
    pub from_dwarf: bool,
}

pub struct SymIndex {
    store: ldb_sys::Mmap,
    tables: [(usize, usize); cache::N_TABLES as usize + 1],
    pub units: Vec<UnitInfo>,
    /// stmt_list -> compilation directory.
    comp_dirs: HashMap<u64, String>,
    pub stats: IndexStats,
    pub cache: CacheInfo,
    pub split: SplitMap,
    line_cache: Mutex<HashMap<(u64, u64), Option<LineLoc>>>,
    file_cache: Mutex<HashMap<(u64, u64), FileName>>,
    /// Abbreviation indexes of units read so far (variables, line breakpoints).
    unit_cache: Mutex<HashMap<(u8, u64), CachedUnit>>,
}

// ---------------------------------------------------------------------------
// Sections

pub fn dwarf_sections(elf: &ElfFile) -> Sections<'_> {
    Sections {
        info: elf.sec(".debug_info"),
        abbrev: elf.sec(".debug_abbrev"),
        str: elf.sec(".debug_str"),
        line_str: elf.sec(".debug_line_str"),
        str_offsets: elf.sec(".debug_str_offsets"),
        addr: elf.sec(".debug_addr"),
        rnglists: elf.sec(".debug_rnglists"),
        ranges: elf.sec(".debug_ranges"),
        loclists: elf.sec(".debug_loclists"),
        loc: elf.sec(".debug_loc"),
        sup_str: &[],
    }
}

pub fn name_sections(elf: &ElfFile) -> NameSections<'_> {
    NameSections {
        info: elf.sec(".debug_info"),
        types: elf.sec(".debug_types"),
        str: elf.sec(".debug_str"),
        line_str: elf.sec(".debug_line_str"),
        sup_str: &[],
        strtab: elf.sec(".strtab"),
        dynstr: elf.sec(".dynstr"),
    }
}

// ---------------------------------------------------------------------------
// Opening

/// Validates and maps an index file for `elf` and split files of digest `digest`.
pub fn open_file(path: &Path, elf: &ElfFile, digest: u64) -> Result<SymIndex, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("cannot open: {e}"))?;
    let m = ldb_sys::Mmap::map(&f).map_err(|e| format!("cannot map: {e}"))?;
    SymIndex::from_store(m, elf, digest)
}

impl SymIndex {
    /// The index of `elf`: a valid cache entry if there is one, else built (and written
    /// to the cache when it is enabled and the file has a build ID).
    pub fn load(elf: &ElfFile) -> Result<SymIndex, String> {
        SymIndex::load_with(elf, &LoadOpts::from_env())
    }

    pub fn load_with(elf: &ElfFile, opts: &LoadOpts) -> Result<SymIndex, String> {
        let t0 = Instant::now();
        let plan = build::plan(elf);
        let ms_plan = t0.elapsed().as_millis();
        let bid = elf.build_id.clone().filter(|b| !b.is_empty());
        let reason = match (&opts.cache, &bid) {
            (Some(dir), Some(bid)) => match SymIndex::load_cached(elf, &plan, dir, bid, opts.budget) {
                Ok(mut ix) => {
                    ix.cache.ms_plan = ms_plan;
                    ix.cache.ms = t0.elapsed().as_millis();
                    return Ok(ix);
                }
                Err(e) => Some(e),
            },
            (None, _) => Some("cache disabled (LDB_INDEX_CACHE=off)".to_string()),
            (_, None) => Some("the file has no build ID".to_string()),
        };
        // Not cached: build into an unlinked temporary file.
        let tmp = opts.cache.as_deref().filter(|d| std::fs::create_dir_all(d).is_ok()).map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
        let (f, p) = cache::temp_file(&tmp, "index")
            .or_else(|_| cache::temp_file(&std::env::temp_dir(), "llmdbg-index"))
            .map_err(|e| format!("cannot create a temporary index file: {e}"))?;
        let _ = std::fs::remove_file(&p);
        let built = build::build(elf, &plan, &f, &tmp, opts.budget)?;
        let m = ldb_sys::Mmap::map(&f).map_err(|e| format!("cannot map the index: {e}"))?;
        let bytes = m.len() as u64;
        let mut ix = SymIndex::from_store(m, elf, plan.digest)?;
        ix.stats = built.stats;
        ix.cache = CacheInfo { status: "built (not cached)".into(), reason, path: None, bytes, ms_plan, ms: t0.elapsed().as_millis() };
        Ok(ix)
    }

    fn loaded(mut ix: SymIndex, path: &Path) -> SymIndex {
        ix.cache = CacheInfo { status: "loaded".into(), reason: None, path: Some(path.to_path_buf()), bytes: ix.store.len() as u64, ms_plan: 0, ms: 0 };
        ix
    }

    fn load_cached(elf: &ElfFile, plan: &build::Plan, dir: &Path, bid: &[u8], budget: usize) -> Result<SymIndex, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let name = cache::entry_name(bid, plan.digest);
        let path = dir.join(&name);
        let mut refused: Option<String> = None;
        if path.exists() {
            match open_file(&path, elf, plan.digest) {
                Ok(ix) => return Ok(SymIndex::loaded(ix, &path)),
                Err(e) => refused = Some(e),
            }
        }
        // Build it, one builder at a time; one that waited loads what the first wrote.
        let _lock = cache::lock_entry(&path).map_err(|e| format!("cannot lock {}: {e}", path.display()))?;
        if path.exists() {
            match open_file(&path, elf, plan.digest) {
                Ok(ix) => return Ok(SymIndex::loaded(ix, &path)),
                Err(e) => {
                    refused = Some(e);
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        let (f, tmp) = cache::temp_file(dir, &name).map_err(|e| format!("cannot write in {}: {e}", dir.display()))?;
        let built = match build::build(elf, plan, &f, dir, budget) {
            Ok(b) => b,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        };
        if let Err(e) = f.sync_data().and_then(|_| std::fs::rename(&tmp, &path)) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("cannot write {}: {e}", path.display()));
        }
        let mut ix = match open_file(&path, elf, plan.digest) {
            Ok(ix) => ix,
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                return Err(format!("the index just written is invalid: {e}"));
            }
        };
        cache::sweep(dir, &cache::hex(&bid[..bid.len().min(cache::MAX_BUILD_ID)]), &name);
        ix.stats = built.stats;
        let status = if refused.is_some() { "rebuilt" } else { "built" };
        ix.cache = CacheInfo { status: status.into(), reason: refused, path: Some(path), bytes: ix.store.len() as u64, ms_plan: 0, ms: 0 };
        Ok(ix)
    }

    /// Checks an index file's bytes against `elf` and reads its small tables.
    fn from_store(store: ldb_sys::Mmap, elf: &ElfFile, digest: u64) -> Result<SymIndex, String> {
        let h = Header::decode(&store, store.len() as u64)?;
        h.check_for(elf.build_id.as_deref().unwrap_or(&[]), digest)?;
        let mut tables = [(0usize, 0usize); cache::N_TABLES as usize + 1];
        for t in &h.tables {
            tables[t.id as usize] = (t.offset as usize, t.len as usize);
        }
        let get = |id: u32| {
            let (o, n) = tables[id as usize];
            &store[o..o + n]
        };
        // The first and last record of each record table must decode.
        let spot: [(u32, fn(&[u8]) -> bool); 10] = [
            (cache::T_UNITS, |b| decode_unit(b).is_ok()),
            (cache::T_UNIT_RANGES, |b| decode_unit_range(b).is_ok()),
            (cache::T_ENTITIES, |b| decode_entity(b).is_ok()),
            (cache::T_INLINES, |b| decode_inline(b).is_ok()),
            (cache::T_CODE_ADDR, |b| decode_code_range(b).is_ok()),
            (cache::T_CODE_DIE, |b| decode_code_range(b).is_ok()),
            (cache::T_SEQS, |b| decode_line_seq(b).is_ok()),
            (cache::T_SYMS, |b| decode_elf_symbol(b).is_ok()),
            (cache::T_NAMES, |b| decode_name(b).is_ok()),
            (cache::T_SIGS, |b| decode_type_sig(b).is_ok()),
        ];
        for (id, ok) in spot {
            let t = get(id);
            let rs = cache::record_size(id);
            if !t.is_empty() && !(ok(&t[..rs]) && ok(&t[t.len() - rs..])) {
                return Err(format!("table {id} holds records that do not decode"));
            }
        }
        if std::env::var("LDB_INDEX_VERIFY").ok().as_deref() == Some("1") {
            verify_all(&store, &h)?;
        }
        let mut units = Vec::new();
        for ch in get(cache::T_UNITS).chunks_exact(UNIT_SIZE) {
            units.push(decode_unit(ch).map_err(|_| "a unit record does not decode".to_string())?);
        }
        let files = build::decode_files(get(cache::T_FILES), get(cache::T_STRINGS)).ok_or("bad split file table")?;
        let mut domains = Vec::new();
        for ch in get(cache::T_DOMAINS).chunks_exact(cache::DOMAIN_SIZE) {
            let d = build::decode_domain(ch).ok_or("bad domain record")?;
            if d.file as usize >= files.len() {
                return Err("a domain names a file that is not listed".into());
            }
            domains.push(d);
        }
        let stats = std::str::from_utf8(get(cache::T_STATS)).ok().and_then(|s| crate::json::Json::parse(s).ok()).map(|j| build::stats_from_json(&j)).unwrap_or_default();
        let split = SplitMap::new(files, domains, elf.sec(".debug_info").len() as u64, elf.sec(".debug_types").len() as u64, elf.sec(".debug_str").len() as u64);
        let mut ix = SymIndex {
            store,
            tables,
            units,
            comp_dirs: HashMap::new(),
            stats,
            cache: CacheInfo::default(),
            split,
            line_cache: Mutex::new(HashMap::new()),
            file_cache: Mutex::new(HashMap::new()),
            unit_cache: Mutex::new(HashMap::new()),
        };
        // A relative compilation directory (`.` in GN and Chromium builds, which compile
        // in the output directory next to the binary) is taken relative to the binary's
        // directory, so source paths are absolute and readable.
        let bin_dir = elf.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let mut comp_dirs = HashMap::new();
        for u in &ix.units {
            if u.flags & UF_HAS_STMT_LIST != 0 && u.flags & UF_TYPE_UNIT == 0 && !u.comp_dir.is_none() {
                if let Some(b) = ix.name_bytes(elf, u.comp_dir) {
                    let c = String::from_utf8_lossy(b).into_owned();
                    let c = if c.starts_with('/') || c.is_empty() || !bin_dir.starts_with('/') { c } else { normalize(&format!("{bin_dir}/{c}")) };
                    comp_dirs.entry(u.stmt_list).or_insert(c);
                }
            }
        }
        ix.comp_dirs = comp_dirs;
        Ok(ix)
    }

    fn t(&self, id: u32) -> &[u8] {
        let (o, n) = self.tables[id as usize];
        &self.store[o..o + n]
    }

    fn tables(&self) -> Tables<'_> {
        Tables { entities: self.t(cache::T_ENTITIES), sigs: self.t(cache::T_SIGS) }
    }

    /// Size of the index file.
    pub fn index_bytes(&self) -> u64 {
        self.store.len() as u64
    }

    /// The bytes of a (virtual) name reference.
    pub fn name_bytes<'a>(&'a self, elf: &'a ElfFile, n: NameRef) -> Option<&'a [u8]> {
        match self.split.name_at(n) {
            NameAt::Main => name_bytes(name_sections(elf), n).ok(),
            NameAt::Split { file, sec, off } => dwo::split_bytes(self.split.files.get(file as usize)?.elf()?, sec, off, n.len),
        }
    }

    fn name_string(&self, elf: &ElfFile, n: NameRef) -> Option<String> {
        self.name_bytes(elf, n).map(|b| String::from_utf8_lossy(b).into_owned())
    }

    pub fn unit_at(&self, src: u8, offset: u64) -> Option<&UnitInfo> {
        let i = self.units.binary_search_by_key(&(src, offset), |u| (u.src, u.offset)).ok()?;
        self.units.get(i)
    }

    fn entity(&self, die: u64, src: u8) -> Option<Entity> {
        let t = self.t(cache::T_ENTITIES);
        let i = entity_by_die(t, die, src).ok()??;
        entity_at(t, i).ok()
    }

    fn inline_rec(&self, die: u64, src: u8) -> Option<Inline> {
        let t = self.t(cache::T_INLINES);
        let n = table_count(t, INLINE_SIZE).ok()?;
        let mut i = lower_bound(t, INLINE_SIZE, KIND_INLINE, 8, die).ok()?;
        while i < n {
            let x = inline_at(t, i).ok()?;
            if x.die != die {
                return None;
            }
            if x.src == src {
                return Some(x);
            }
            i += 1;
        }
        None
    }

    /// The qualified name of an entity (`ns::Class::f`), following specification and
    /// origin links to the DIE that has the name.
    pub fn entity_name(&self, elf: &ElfFile, e: Entity) -> Option<String> {
        let named = naming_entity(self.tables(), e).ok()?;
        if named.name.is_none() {
            return None;
        }
        let mut parts = vec![self.name_string(elf, named.name)?];
        let mut scope = named.scope;
        let mut src = named.src;
        for _ in 0..64 {
            if scope == 0 {
                break;
            }
            let Some(s) = self.entity(scope, src) else { break };
            let Ok(sn) = naming_entity(self.tables(), s) else { break };
            let comp = if sn.name.is_none() {
                if sn.class == CLASS_NAMESPACE {
                    "(anonymous namespace)".to_string()
                } else {
                    "(anonymous)".to_string()
                }
            } else {
                self.name_string(elf, sn.name)?
            };
            parts.push(comp);
            scope = sn.scope;
            src = sn.src;
        }
        parts.reverse();
        Some(parts.join("::"))
    }

    fn linkage_name(&self, elf: &ElfFile, e: Entity) -> Option<String> {
        let mut cur = e;
        for _ in 0..16 {
            if !cur.linkage.is_none() {
                return self.name_string(elf, cur.linkage);
            }
            let (t, k) = if cur.spec_kind == REF_UNIT || cur.spec_kind == REF_INFO {
                (cur.spec, cur.spec_kind)
            } else {
                (cur.origin, cur.origin_kind)
            };
            if k != REF_UNIT && k != REF_INFO {
                return None;
            }
            cur = self.entity(t, if k == REF_INFO { SRC_INFO } else { cur.src })?;
        }
        None
    }

    fn sym_name(&self, elf: &ElfFile, s: ElfSymbol) -> String {
        name_bytes(name_sections(elf), s.name).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
    }

    /// The ELF function symbol containing `addr`, with its offset.
    pub fn elf_symbol_at(&self, elf: &ElfFile, addr: u64) -> Option<(String, u64, bool)> {
        let t = self.t(cache::T_SYMS);
        let s = symbol_for_address(t, addr, MAX_SCAN).ok()??;
        // Several symbols often share an address (aliases, versioned names): prefer a
        // global function name without a version suffix.
        let lo = lower_bound(t, ELF_SYMBOL_SIZE, KIND_ELF_SYMBOL, 8, s.address).ok()?;
        let hi = upper_bound(t, ELF_SYMBOL_SIZE, KIND_ELF_SYMBOL, 8, s.address).ok()?;
        let mut best = (self.sym_score(elf, s), s);
        for i in lo..hi.min(lo + 64) {
            if let Ok(c) = elf_symbol_at(t, i) {
                let covers = addr - c.address < c.size || (c.size == 0 && addr == c.address);
                if covers {
                    let sc = self.sym_score(elf, c);
                    if sc > best.0 {
                        best = (sc, c);
                    }
                }
            }
        }
        let name = self.sym_name(elf, best.1);
        let name = match name.split_once('@') {
            Some((n, _)) if !n.is_empty() => n.to_string(),
            _ => name,
        };
        let data = best.1.sym_type != STT_FUNC && best.1.sym_type != STT_GNU_IFUNC;
        Some((name, best.1.address, data))
    }

    fn sym_score(&self, elf: &ElfFile, s: ElfSymbol) -> u32 {
        let name = self.sym_name(elf, s);
        let func = (s.sym_type == STT_FUNC || s.sym_type == STT_GNU_IFUNC) as u32;
        let bind = match s.bind {
            1 => 2,
            2 => 1,
            _ => 0,
        };
        // The name a program calls (`calloc`, `printf`, a weak symbol in glibc) over its
        // internal aliases (`__libc_calloc`, `_IO_printf`), whatever their binding.
        let plain = if name.starts_with("__") {
            0
        } else if name.starts_with('_') {
            1
        } else {
            2
        };
        func * 64 + (!name.contains('@')) as u32 * 32 + plain * 8 + bind * 2
    }

    /// The function containing `addr`: a PLT entry (`printf@plt`), a GOT slot
    /// (`malloc@got`, data), else from DWARF if it describes the address, else the ELF
    /// symbol table.
    pub fn function_at(&self, elf: &ElfFile, addr: u64) -> Option<FuncHit> {
        if let Some(e) = elf.plt().lookup(addr) {
            let name = match e.name.strip_suffix("@plt").and_then(|n| mangled_components(n.as_bytes())) {
                Some(c) if c.len() > 1 => format!("{}@plt", c.join("::")),
                _ => e.name.clone(),
            };
            return Some(FuncHit { name, low: e.start, die: None, data: false });
        }
        if let Some(g) = elf.plt().got_slot(addr) {
            if let Some(name) = self.got_name(elf, &g.held) {
                return Some(FuncHit { name, low: g.addr, die: None, data: true });
            }
        }
        if let Ok(Some(c)) = function_at(self.t(cache::T_CODE_ADDR), addr, MAX_SCAN) {
            let name = self
                .entity(c.die, c.src)
                .and_then(|e| self.entity_name(elf, e))
                .map(|n| self.qualify(elf, n, c.low))
                .or_else(|| self.elf_symbol_at(elf, addr).map(|x| x.0))
                .unwrap_or_else(|| "??".to_string());
            return Some(FuncHit { name, low: c.low, die: Some((c.die, c.unit, c.src)), data: false });
        }
        let (name, low, data) = self.elf_symbol_at(elf, addr)?;
        // A C++ symbol without DWARF: its nested name, when the mangling is a plain one.
        let name = match mangled_components(name.as_bytes()) {
            Some(c) if c.len() > 1 => c.join("::"),
            _ => name,
        };
        Some(FuncHit { name, low, die: None, data })
    }

    /// The name of a GOT slot (`crate::plt`) from what it holds: `malloc@got`,
    /// `ns::f@got`, `stdout+0x8@got`, `errno@gottpoff`. The relocation's symbol, else the
    /// symbol at the address it stores (an IFUNC's, `strlen@got`, for its resolver,
    /// `*ABS*+0x439c00@got` when there is none). `None` for an address no symbol covers.
    fn got_name(&self, elf: &ElfFile, held: &crate::plt::Held) -> Option<String> {
        use crate::plt::Held;
        let (name, off, suffix) = match held {
            Held::Symbol(n, d) => (n.clone(), *d, "got"),
            Held::TpOff(n, d) => (n.clone(), *d, "gottpoff"),
            Held::Ifunc(r) => match self.elf_symbol_at(elf, *r).filter(|x| x.1 == *r) {
                Some(x) => (x.0, 0, "got"),
                None => (format!("*ABS*+{r:#x}"), 0, "got"),
            },
            Held::Addr(a) => self.elf_symbol_at(elf, *a).map(|x| (x.0, a.wrapping_sub(x.1) as i64, "got"))?,
        };
        let name = match mangled_components(name.as_bytes()) {
            Some(c) if c.len() > 1 => c.join("::"),
            _ => name,
        };
        Some(match off {
            0 => format!("{name}@{suffix}"),
            d if d < 0 => format!("{name}-{:#x}@{suffix}", d.unsigned_abs()),
            d => format!("{name}+{d:#x}@{suffix}"),
        })
    }

    /// The start of the function containing `addr` (for the unwinder's entry-point rule).
    pub fn function_start(&self, addr: u64) -> Option<u64> {
        self.function_start_in(None, addr)
    }

    /// `function_start`, with the PLT entries of `elf` when given.
    pub fn function_start_in(&self, elf: Option<&ElfFile>, addr: u64) -> Option<u64> {
        if let Some(e) = elf.and_then(|f| f.plt().lookup(addr)) {
            return Some(e.start);
        }
        let syms = self.t(cache::T_SYMS);
        if let Ok(Some(c)) = function_at(self.t(cache::T_CODE_ADDR), addr, MAX_SCAN) {
            let by_die = self.t(cache::T_CODE_DIE);
            if let Ok((lo, hi)) = ranges_of(by_die, c.die) {
                let mut best = c.low;
                for i in lo..hi {
                    if let Ok(r) = code_range_at(by_die, i) {
                        if r.depth == 0 && r.low < best && r.func == c.func {
                            best = r.low;
                        }
                    }
                }
                // The entry is the low of the first listed range; ranges are not kept in
                // order, so prefer an ELF symbol at one of them.
                if let Ok(Some(s)) = symbol_for_address(syms, addr, MAX_SCAN) {
                    if s.address == c.low || s.address == best {
                        return Some(s.address);
                    }
                }
                return Some(c.low);
            }
            return Some(c.low);
        }
        symbol_for_address(syms, addr, MAX_SCAN).ok()?.map(|s| s.address)
    }

    /// The unit whose line program describes `addr` (via its function's unit).
    fn program_for(&self, addr: u64) -> Option<u64> {
        if let Ok(Some(c)) = function_at(self.t(cache::T_CODE_ADDR), addr, MAX_SCAN) {
            if let Some(u) = self.unit_at(c.src, c.unit) {
                if u.flags & UF_HAS_STMT_LIST != 0 {
                    return Some(u.stmt_list);
                }
            }
        }
        if let Ok(Some(r)) = unit_for_address(self.t(cache::T_UNIT_RANGES), addr, MAX_SCAN) {
            if let Some(u) = self.unit_at(r.src, r.unit) {
                if u.flags & UF_HAS_STMT_LIST != 0 {
                    return Some(u.stmt_list);
                }
            }
        }
        None
    }

    fn program<'a>(&self, elf: &'a ElfFile, off: u64) -> Option<LineProgram<'a>> {
        LineProgram::parse(elf.sec(".debug_line"), off as usize, elf.sec(".debug_line_str"), elf.sec(".debug_str")).ok()
    }

    /// The file `idx` of program `prog`: (display name, full path).
    pub fn file_name(&self, elf: &ElfFile, prog: u64, idx: u64) -> Option<(String, String)> {
        if let Some(v) = self.file_cache.lock().unwrap().get(&(prog, idx)) {
            return v.clone();
        }
        let v = self.file_name_uncached(elf, prog, idx);
        self.file_cache.lock().unwrap().insert((prog, idx), v.clone());
        v
    }

    fn file_name_uncached(&self, elf: &ElfFile, prog: u64, idx: u64) -> Option<(String, String)> {
        let p = self.program(elf, prog)?;
        let e = p.file(idx).ok()?;
        let name = String::from_utf8_lossy(p.string(e.path).ok()??).into_owned();
        let comp = self.comp_dirs.get(&prog).cloned().unwrap_or_default();
        let dir = match p.directory(e.directory_index) {
            Ok(Some(d)) => p.string(d.path).ok().flatten().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default(),
            _ => comp.clone(),
        };
        let full = if name.starts_with('/') || dir.is_empty() {
            name.clone()
        } else if dir.starts_with('/') || comp.is_empty() {
            format!("{dir}/{name}")
        } else {
            format!("{comp}/{dir}/{name}")
        };
        let full = normalize(&full);
        // Shown: relative to the compilation directory when inside it, else the file name
        // (the full path is in `path`; `frame` and `info` show it).
        let base = || full.rsplit('/').next().unwrap_or(&full).to_string();
        let display = if !comp.is_empty() {
            match full.strip_prefix(&format!("{}/", normalize(&comp))) {
                Some(rel) => rel.to_string(),
                None => base(),
            }
        } else {
            base()
        };
        Some((display, full))
    }

    /// The line-table row covering `addr`.
    pub fn line_at(&self, elf: &ElfFile, addr: u64) -> Option<LineLoc> {
        let prog = self.program_for(addr);
        let key = (prog.unwrap_or(u64::MAX), addr);
        if let Some(v) = self.line_cache.lock().unwrap().get(&key) {
            return v.clone();
        }
        let v = self.line_at_uncached(elf, addr, prog);
        self.line_cache.lock().unwrap().insert(key, v.clone());
        v
    }

    fn line_at_uncached(&self, elf: &ElfFile, addr: u64, prog: Option<u64>) -> Option<LineLoc> {
        let seqs = self.t(cache::T_SEQS);
        let seq = match prog {
            Some(p) => line_seq_in_program(seqs, addr, p, MAX_SCAN).ok().flatten(),
            None => None,
        }
        .or_else(|| line_seq_for_address(seqs, addr, MAX_SCAN).ok().flatten())?;
        let p = self.program(elf, seq.program)?;
        let row = ldb_symbols::lines::row_in_seq(p, seq.start, addr).ok()??;
        let (file, path) = self.file_name(elf, seq.program, row.file).unwrap_or_else(|| ("??".into(), "??".into()));
        Some(LineLoc { file, path, line: row.line, column: row.column })
    }

    /// The inlined-call chain at `addr`, innermost first, ending with the function
    /// itself. Each level's `call` is the call site in the next outer level.
    pub fn inline_chain(&self, elf: &ElfFile, addr: u64) -> Vec<InlineLevel> {
        let mut buf = [CodeRange { owner: 0, src: 0, depth: 0, low: 0, high: 0, die: 0, func: 0, unit: 0 }; 64];
        let n = inline_chain(self.t(cache::T_CODE_ADDR), addr, MAX_SCAN, &mut buf).unwrap_or(0);
        let mut out = Vec::new();
        for c in &buf[..n] {
            if c.depth == 0 {
                let name = self.entity(c.die, c.src).and_then(|e| self.entity_name(elf, e)).map(|n| self.qualify(elf, n, c.low)).unwrap_or_else(|| "??".to_string());
                out.push(InlineLevel { name, call: None, inlined: false, low: c.low, die: c.die });
            } else {
                let rec = self.inline_rec(c.die, c.src);
                let name = rec
                    .and_then(|r| {
                        if r.origin_kind != REF_UNIT && r.origin_kind != REF_INFO {
                            return None;
                        }
                        let src = if r.origin_kind == REF_INFO { SRC_INFO } else { r.src };
                        self.entity(r.origin, src)
                    })
                    .and_then(|e| self.entity_name(elf, e))
                    .unwrap_or_else(|| "??".to_string());
                let call = rec.and_then(|r| {
                    let u = self.unit_at(r.src, r.unit)?;
                    if u.flags & UF_HAS_STMT_LIST == 0 || r.call_file == 0 && r.call_line == 0 {
                        return None;
                    }
                    let (file, path) = self.file_name(elf, u.stmt_list, r.call_file)?;
                    Some(LineLoc { file, path, line: r.call_line, column: r.call_column })
                });
                out.push(InlineLevel { name, call, inlined: true, low: c.low, die: c.die });
            }
        }
        out
    }

    /// Inlined calls whose abstract origin is (`origin`, `src`): their inline indexes.
    fn inlined_copies(&self, origin: u64, src: u8) -> Vec<u32> {
        let t = self.t(cache::T_INLINE_ORIGIN);
        let n = t.len() / cache::ORIGIN_SIZE;
        let key = |i: usize| {
            let r = &t[i * cache::ORIGIN_SIZE..(i + 1) * cache::ORIGIN_SIZE];
            (u64::from_le_bytes(r[..8].try_into().unwrap()), r[8], u32::from_le_bytes(r[12..16].try_into().unwrap()))
        };
        let (mut lo, mut hi) = (0usize, n);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let k = key(mid);
            if (k.0, k.1) < (origin, src) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut out = Vec::new();
        while lo < n {
            let k = key(lo);
            if (k.0, k.1) != (origin, src) {
                break;
            }
            out.push(k.2);
            lo += 1;
        }
        out
    }

    /// Template functions whose name without template arguments hashes to `h`.
    fn template_matches(&self, h: u64) -> Vec<u32> {
        let t = self.t(cache::T_TEMPLATES);
        let n = t.len() / cache::TEMPLATE_SIZE;
        let key = |i: usize| {
            let r = &t[i * cache::TEMPLATE_SIZE..(i + 1) * cache::TEMPLATE_SIZE];
            (u64::from_le_bytes(r[..8].try_into().unwrap()), u32::from_le_bytes(r[8..12].try_into().unwrap()))
        };
        let (mut lo, mut hi) = (0usize, n);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if key(mid).0 < h {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut out = Vec::new();
        while lo < n && key(lo).0 == h {
            out.push(key(lo).1);
            lo += 1;
        }
        out
    }

    /// Functions (and inlined copies) named `q`: a qualified name (`ns::C::f`, also
    /// matching a suffix of the qualified name at a `::`), a plain last component, or a
    /// linkage/ELF symbol name.
    pub fn lookup_function(&self, elf: &ElfFile, q: &str) -> Vec<NameMatch> {
        if q.ends_with("@plt") {
            // A PLT entry: `break printf@plt` (the stub, not the function).
            return elf.plt().entries.iter().filter(|e| e.name == q).map(|e| NameMatch { name: e.name.clone(), addr: e.start, inlined: false, from_dwarf: false }).collect();
        }
        let last = last_component(q);
        let mut out: Vec<NameMatch> = Vec::new();
        let names = self.t(cache::T_NAMES);
        let Ok((lo, hi)) = lookup_name(names, last.as_bytes()) else { return out };
        // Without template arguments in the query, `total` also means `total<int>`.
        let untemplated = !q.contains('<');
        let matches_q = |full: &str| {
            let f = if untemplated { strip_templates_all(full) } else { full.to_string() };
            f == q || f.ends_with(&format!("::{q}"))
        };
        let mut cands: Vec<NameEntry> = (lo..hi.min(lo + 100_000)).filter_map(|i| name_at(names, i).ok()).collect();
        if untemplated {
            let h = ldb_symbols::hash::component_hash(last.as_bytes());
            for idx in self.template_matches(h) {
                cands.push(NameEntry { flags: NF_LAST, target_kind: TARGET_ENTITY, hash: h, target: idx as u64 });
            }
        }
        let ents = self.t(cache::T_ENTITIES);
        let inls = self.t(cache::T_INLINES);
        for n in cands {
            if n.target_kind == TARGET_ENTITY {
                let Ok(e) = entity_at(ents, n.target as usize) else { continue };
                if e.class != CLASS_FUNCTION {
                    continue;
                }
                let full = self.entity_name(elf, e).unwrap_or_default();
                let link = self.linkage_name(elf, e);
                if !matches_q(&full) && link.as_deref() != Some(q) {
                    continue;
                }
                if e.flags & (EF_HAS_PC | EF_HAS_RANGES) != 0 {
                    if let Some(a) = self.function_start_of_die(elf, e.die) {
                        out.push(NameMatch { name: full.clone(), addr: a, inlined: false, from_dwarf: true });
                    }
                }
                // Inlined copies of this function (the abstract instance or a concrete
                // out-of-line copy pointing to it).
                let origin = (e.origin_kind == REF_UNIT || e.origin_kind == REF_INFO).then_some((e.origin, if e.origin_kind == REF_INFO { SRC_INFO } else { e.src }));
                for (o, s) in [Some((e.die, e.src)), origin].into_iter().flatten() {
                    for idx in self.inlined_copies(o, s) {
                        if let Ok(x) = inline_at(inls, idx as usize) {
                            if let Some(a) = self.lowest_of_die(x.die) {
                                out.push(NameMatch { name: full.clone(), addr: a, inlined: true, from_dwarf: true });
                            }
                        }
                    }
                }
            } else if n.target_kind == TARGET_ELF_SYMBOL {
                let Ok(s) = elf_symbol_at(self.t(cache::T_SYMS), n.target as usize) else { continue };
                if s.sym_type != STT_FUNC && s.sym_type != STT_GNU_IFUNC {
                    continue;
                }
                let name = self.sym_name(elf, s);
                if name == q || name == last && !q.contains("::") {
                    out.push(NameMatch { name, addr: s.address, inlined: false, from_dwarf: false });
                }
            }
        }
        // A qualified name DWARF does not qualify (line-tables-only units: names without
        // their namespaces and classes): match the mangled ELF symbol names.
        if out.is_empty() && q.contains("::") && !q.contains('<') {
            out = self.lookup_mangled(elf, q);
        }
        // DWARF describes the function better than the symbol table (which also names
        // `.cold` parts and aliases): when it found any, symbol matches are dropped.
        if out.iter().any(|m| m.from_dwarf) {
            out.retain(|m| m.from_dwarf);
        }
        // One location per address.
        out.sort_by_key(|m| (m.addr, !m.from_dwarf, m.inlined));
        out.dedup_by_key(|m| m.addr);
        out
    }

    /// `name` (from DWARF) qualified by the mangled ELF symbol at `low`, when DWARF gave
    /// no scope (line-tables-only units) and the symbol's nested name ends with `name`.
    fn qualify(&self, elf: &ElfFile, name: String, low: u64) -> String {
        if name.contains("::") {
            return name;
        }
        let Ok(Some(s)) = symbol_for_address(self.t(cache::T_SYMS), low, MAX_SCAN) else { return name };
        if s.address != low {
            return name;
        }
        let Ok(b) = name_bytes(name_sections(elf), s.name) else { return name };
        match mangled_components(b) {
            Some(c) if c.len() > 1 && c.last() == Some(&name.as_str()) => c.join("::"),
            _ => name,
        }
    }

    /// Functions whose mangled ELF symbol has the nested name `q` (or ends with it at a
    /// `::`): a scan of the symbol table, for binaries whose DWARF lacks the scopes.
    fn lookup_mangled(&self, elf: &ElfFile, q: &str) -> Vec<NameMatch> {
        let want: Vec<&str> = q.split("::").collect();
        let t = self.t(cache::T_SYMS);
        let ns = name_sections(elf);
        let mut out = Vec::new();
        for i in 0..t.len() / ELF_SYMBOL_SIZE {
            let Ok(s) = elf_symbol_at(t, i) else { continue };
            if s.sym_type != STT_FUNC && s.sym_type != STT_GNU_IFUNC || s.address == 0 {
                continue;
            }
            let Ok(b) = name_bytes(ns, s.name) else { continue };
            if !b.starts_with(b"_ZN") {
                continue;
            }
            let Some(c) = mangled_components(b) else { continue };
            if c.len() >= want.len() && c[c.len() - want.len()..] == want[..] {
                let dwarf = self.function_range(s.address).is_some_and(|r| r.low == s.address);
                out.push(NameMatch { name: c.join("::"), addr: s.address, inlined: false, from_dwarf: dwarf });
            }
        }
        out
    }

    fn lowest_of_die(&self, die: u64) -> Option<u64> {
        let t = self.t(cache::T_CODE_DIE);
        let (lo, hi) = ranges_of(t, die).ok()?;
        (lo..hi).filter_map(|i| code_range_at(t, i).ok()).map(|c| c.low).min()
    }

    fn function_start_of_die(&self, elf: &ElfFile, die: u64) -> Option<u64> {
        let t = self.t(cache::T_CODE_DIE);
        let (lo, hi) = ranges_of(t, die).ok()?;
        let lows: Vec<u64> = (lo..hi).filter_map(|i| code_range_at(t, i).ok()).filter(|c| c.depth == 0).map(|c| c.low).collect();
        if lows.len() > 1 {
            // A function split in hot and cold parts: the entry is where a symbol starts
            // whose name is not a `.cold` part.
            for &l in &lows {
                if let Ok(Some(s)) = symbol_for_address(self.t(cache::T_SYMS), l, MAX_SCAN) {
                    let name = self.sym_name(elf, s);
                    if s.address == l && !name.contains(".cold") {
                        return Some(l);
                    }
                }
            }
        }
        lows.into_iter().min()
    }

    /// The compilation directory and line program of the unit `u`.
    fn unit_lines(&self, elf: &ElfFile, u: &UnitInfo) -> Option<(u64, Vec<u8>)> {
        if u.flags & UF_HAS_STMT_LIST == 0 || u.flags & UF_TYPE_UNIT != 0 {
            return None;
        }
        let comp = self.name_bytes(elf, u.comp_dir).map(|b| b.to_vec()).unwrap_or_default();
        Some((u.stmt_list, comp))
    }

    /// Addresses for `file:line` (link-time), as gdb chooses them: ldb-scope's
    /// `line_breakpoints` in every unit whose line program has the file. If the line has
    /// no code, the next line that has. Returns (line used, addresses).
    pub fn lines_for(&self, elf: &ElfFile, file: &str, line: u64) -> (u64, Vec<u64>) {
        let mut found: Vec<(u64, bool, Vec<u64>)> = Vec::new();
        for u in self.units.iter().filter(|u| u.src == SRC_INFO) {
            // A skeleton whose split unit was read: the split unit (listed too) has the
            // same line program and the DIEs.
            if u.flags & UF_NEEDS_DWO != 0 && self.split.domain_of_skeleton(u.offset).is_some() {
                continue;
            }
            let Some((stmt, comp)) = self.unit_lines(elf, u) else { continue };
            let Some(p) = self.program(elf, stmt) else { continue };
            match ldb_scope::lines::matching_files(p, file.as_bytes(), &comp) {
                Ok(fs) if fs.count > 0 || fs.overflow => {}
                _ => continue,
            }
            let Some(ux) = self.unit_idx(elf, SRC_INFO, u.offset) else { continue };
            let Some(v) = ux.view(self, elf) else { continue };
            let entry_only = gnu_with_lists(&v);
            let mut path = [ldb_scope::scope::EMPTY_ENTRY; 64];
            let mut out = [0u64; 512];
            let mut scratch = [0u64; 512];
            if let Ok(b) = ldb_scope::breakpoints::line_breakpoints(v.r, p, file.as_bytes(), &comp, line, entry_only, &mut path, &mut out, &mut scratch) {
                if b.count > 0 {
                    found.push((b.line, b.exact, out[..b.count].to_vec()));
                }
            }
        }
        // An exact line anywhere wins; else the nearest following line with code.
        let exact = found.iter().any(|f| f.1);
        let best = if exact { line } else { found.iter().map(|f| f.0).min().unwrap_or(line) };
        let mut addrs: Vec<u64> = found.into_iter().filter(|f| if exact { f.1 } else { f.0 == best }).flat_map(|f| f.2).collect();
        addrs.sort_unstable();
        addrs.dedup();
        (best, addrs)
    }

    /// The breakpoint address of the function starting at `low` (link-time): ldb-scope's
    /// post-prologue address (`prologue_end`, else the second line, else the second row,
    /// else the entry); the entry itself for GCC units with location lists, as gdb does.
    pub fn after_prologue(&self, elf: &ElfFile, low: u64) -> u64 {
        let Some(c) = function_at(self.t(cache::T_CODE_ADDR), low, MAX_SCAN).ok().flatten() else { return low };
        let Some(u) = self.unit_at(c.src, c.unit) else { return low };
        let Some((stmt, _)) = self.unit_lines(elf, u) else { return low };
        if let Some(ux) = self.unit_idx(elf, c.src, c.unit) {
            if let Some(v) = ux.view(self, elf) {
                if gnu_with_lists(&v) {
                    return low;
                }
            }
        }
        let Some(p) = self.program(elf, stmt) else { return low };
        let from = line_seq_in_program(self.t(cache::T_SEQS), low, stmt, MAX_SCAN).ok().flatten().map(|q| q.start as usize).unwrap_or(0);
        match ldb_scope::lines::after_prologue(p, from, low, c.high) {
            Ok(pe) => pe.address,
            Err(_) => low,
        }
    }

    /// The function range (DWARF) containing `addr`: its DIE, unit and section.
    pub fn function_range(&self, addr: u64) -> Option<CodeRange> {
        function_at(self.t(cache::T_CODE_ADDR), addr, MAX_SCAN).ok().flatten()
    }

    /// `[low, high)` of the function code containing `addr` (link-time): its DWARF range,
    /// else the extent of its ELF symbol (`None` for a symbol without a size).
    pub fn function_bounds(&self, addr: u64) -> Option<(u64, u64)> {
        if let Some(c) = self.function_range(addr) {
            return Some((c.low, c.high));
        }
        let s = symbol_for_address(self.t(cache::T_SYMS), addr, MAX_SCAN).ok()??;
        (s.size > 0 && addr.wrapping_sub(s.address) < s.size).then(|| (s.address, s.address + s.size))
    }

    /// Variables with a static address named `q` (qualified, last component or linkage
    /// name): (link-time address, DIE, unit offset, section kind).
    pub fn lookup_variable(&self, elf: &ElfFile, q: &str) -> Vec<(u64, u64, u64, u8)> {
        let last = last_component(q);
        let mut out = Vec::new();
        let names = self.t(cache::T_NAMES);
        let Ok((lo, hi)) = lookup_name(names, last.as_bytes()) else { return out };
        for i in lo..hi.min(lo + 10_000) {
            let Ok(n) = name_at(names, i) else { continue };
            if n.target_kind != TARGET_ENTITY {
                continue;
            }
            let Ok(e) = entity_at(self.t(cache::T_ENTITIES), n.target as usize) else { continue };
            if e.class != CLASS_VARIABLE || e.flags & EF_HAS_ADDRESS == 0 || e.flags & EF_TLS != 0 {
                continue;
            }
            let full = self.entity_name(elf, e).unwrap_or_default();
            if full == q || full.ends_with(&format!("::{q}")) || self.linkage_name(elf, e).as_deref() == Some(q) {
                out.push((e.address, e.die, e.unit, e.src));
            }
        }
        out.sort_unstable();
        out.dedup_by_key(|x| x.0);
        out
    }

    /// Named types (`print` expressions: casts, `sizeof`, `E::name`) called `q`
    /// (qualified, or matching a suffix of the qualified name at a `::`) whose DWARF tag
    /// is one of `tags`: (DIE, unit offset, section kind, is a declaration), definitions
    /// first. Split units keep only the types their functions and variables use.
    pub fn lookup_type(&self, elf: &ElfFile, tags: &[u16], q: &str) -> Vec<(u64, u64, u8, bool)> {
        let last = last_component(q);
        let mut out: Vec<(bool, bool, u8, u64, u64)> = Vec::new();
        let names = self.t(cache::T_NAMES);
        let Ok((lo, hi)) = lookup_name(names, last.as_bytes()) else { return Vec::new() };
        for i in lo..hi.min(lo + 10_000) {
            let Ok(n) = name_at(names, i) else { continue };
            if n.target_kind != TARGET_ENTITY {
                continue;
            }
            let Ok(e) = entity_at(self.t(cache::T_ENTITIES), n.target as usize) else { continue };
            if e.class != CLASS_TYPE || !tags.contains(&e.tag) {
                continue;
            }
            let full = self.entity_name(elf, e).unwrap_or_default();
            if full == q || full.ends_with(&format!("::{q}")) {
                out.push((e.flags & EF_DECLARATION != 0, e.flags & EF_IN_FUNCTION != 0, e.src, e.die, e.unit));
            }
        }
        // Definitions first, then types at file scope, then by position (deterministic).
        out.sort_unstable();
        out.dedup_by_key(|x| (x.2, x.3));
        out.into_iter().map(|(decl, _, src, die, unit)| (die, unit, src, decl)).collect()
    }

    /// The qualified name and DWARF tag of the entity at DIE `die` (virtual offset) of
    /// section `src`, if the index has it.
    pub fn entity_name_at(&self, elf: &ElfFile, die: u64, src: u8) -> Option<(String, u16)> {
        let e = self.entity(die, src)?;
        Some((self.entity_name(elf, e)?, e.tag))
    }

    /// The DIE reader of the unit at (virtual) offset `off` of section `src` (cached).
    pub fn unit_idx(&self, elf: &ElfFile, src: u8, off: u64) -> Option<Arc<UnitIdx>> {
        if let Some(u) = self.unit_cache.lock().unwrap().get(&(src, off)) {
            return u.clone();
        }
        let u = UnitIdx::new(self, elf, src, off).map(Arc::new);
        let mut c = self.unit_cache.lock().unwrap();
        if c.len() > 4096 {
            c.clear();
        }
        c.insert((src, off), u.clone());
        u
    }

    /// The type unit with signature `sig`: (section kind, unit offset).
    pub fn type_unit(&self, sig: u64) -> Option<(u8, u64)> {
        let t = type_sig_for(self.t(cache::T_SIGS), sig).ok()??;
        Some((t.src, t.unit))
    }

    /// The unit containing the DIE at (virtual) section offset `die`.
    pub fn unit_of_die(&self, src: u8, die: u64) -> Option<&UnitInfo> {
        let i = self.units.partition_point(|u| (u.src, u.offset) <= (src, die));
        let u = self.units.get(i.checked_sub(1)?)?;
        (u.src == src && die < u.end).then_some(u)
    }

    pub fn has_dwarf_for(&self, addr: u64) -> bool {
        matches!(function_at(self.t(cache::T_CODE_ADDR), addr, MAX_SCAN), Ok(Some(_)))
    }

    /// The raw bytes of a table (tests and tools).
    pub fn table_bytes(&self, id: u32) -> &[u8] {
        self.t(id)
    }

    /// Full verification of the index file: every table's checksum and order (what
    /// `LDB_INDEX_VERIFY=1` checks on open).
    pub fn verify(&self) -> Result<(), String> {
        let h = Header::decode(&self.store, self.store.len() as u64)?;
        verify_all(&self.store, &h)
    }
}

/// Full verification (`LDB_INDEX_VERIFY=1`): table checksums and the order of every
/// sorted table.
fn verify_all(store: &[u8], h: &Header) -> Result<(), String> {
    for t in &h.tables {
        let b = &store[t.offset as usize..(t.offset + t.len) as usize];
        if cache::table_hash(b) != t.checksum {
            return Err(format!("table {} checksum mismatch", t.id));
        }
    }
    let order = [
        (cache::T_UNIT_RANGES, ORDER_UNIT_RANGE),
        (cache::T_ENTITIES, ORDER_ENTITY),
        (cache::T_INLINES, ORDER_INLINE),
        (cache::T_CODE_ADDR, ORDER_CODE_BY_ADDRESS),
        (cache::T_CODE_DIE, ORDER_CODE_BY_DIE),
        (cache::T_SEQS, ORDER_LINE_SEQ),
        (cache::T_SYMS, ORDER_ELF_SYMBOL),
        (cache::T_NAMES, ORDER_NAME),
        (cache::T_SIGS, ORDER_TYPE_SIG),
    ];
    for (id, o) in order {
        let t = h.table(id).ok_or_else(|| format!("table {id} missing"))?;
        let b = &store[t.offset as usize..(t.offset + t.len) as usize];
        if !is_sorted(b, o).map_err(|e| format!("table {id}: {e:?}"))? {
            return Err(format!("table {id} is not sorted"));
        }
    }
    Ok(())
}

/// One unit's DIE reader: its header and abbreviation index (owned), from which a
/// `Resolver` over the unit's sections (the binary's, or its split file's) is made on
/// demand. `off` is the offset in the unit's own section; `voff` the virtual offset the
/// index records use.
pub struct UnitIdx {
    pub src: u8,
    pub off: usize,
    pub voff: u64,
    /// The split domain (index into `SplitMap::domains`).
    pub domain: Option<u32>,
    header: ldb_dwarf::UnitHeader,
    abbrev: usize,
    slots: Vec<usize>,
    complete: bool,
    /// The skeleton's bases (split compile units).
    skel: Option<UnitBases>,
}

/// A unit's resolver, the name sections its name references point into, and the virtual
/// base of its section (index offset = local offset + `base`).
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub r: Resolver<'a>,
    pub names: NameSections<'a>,
    pub base: u64,
}

impl View<'_> {
    pub fn name(&self, n: NameRef) -> Option<String> {
        name_bytes(self.names, n).ok().map(|b| String::from_utf8_lossy(b).into_owned())
    }
}

impl UnitIdx {
    pub fn new(idx: &SymIndex, elf: &ElfFile, src: u8, voff: u64) -> Option<UnitIdx> {
        let (domain, sec, abbrev_sec, off, skel) = match idx.split.domain_of(src, voff) {
            Some((di, d)) => {
                let f = idx.split.files.get(d.file as usize)?.elf()?;
                let k = if src == SRC_TYPES { dwo::S_TYPES } else { dwo::S_INFO };
                let off = usize::try_from(voff - d.base(src)).ok()?;
                let skel = if d.skeleton == NO_SKELETON { None } else { build::skeleton_bases(elf, d.skeleton) };
                (Some(di), dwo::contrib(f, d, k), dwo::contrib(f, d, dwo::S_ABBREV), off, skel)
            }
            None => {
                let sec = if src == SRC_TYPES { elf.sec(".debug_types") } else { elf.sec(".debug_info") };
                (None, sec, elf.sec(".debug_abbrev"), usize::try_from(voff).ok()?, None)
            }
        };
        let header = if src == SRC_TYPES { type_unit_header_at(sec, off) } else { unit_header_at(sec, off) }.ok()?;
        let abbrev = ldb_dwarf::to_usize(header.abbrev_offset).ok()?;
        let info = scan_table(abbrev_sec, abbrev).ok()?;
        let n = (info.max_code as usize).saturating_add(1).min(build::SLOT_CAP);
        let mut slots = vec![0usize; n];
        let complete = index_table(abbrev_sec, abbrev, &mut slots).ok()?;
        let skel = if header.is_type_unit() { None } else { skel };
        Some(UnitIdx { src, off, voff, domain, header, abbrev, slots, complete, skel })
    }

    /// The unit's resolver and name sections.
    pub fn view<'a>(&'a self, idx: &'a SymIndex, elf: &'a ElfFile) -> Option<View<'a>> {
        match self.domain {
            None => {
                let secs = dwarf_sections(elf);
                let sec = if self.src == SRC_TYPES { elf.sec(".debug_types") } else { secs.info };
                let unit = Unit::new(sec, self.header, Abbrevs::indexed(secs.abbrev, self.abbrev, &self.slots, self.complete)).ok()?;
                let bases = unit.bases(secs.addr).ok()?;
                Some(View { r: Resolver { unit, secs, bases, src: self.src }, names: name_sections(elf), base: 0 })
            }
            Some(di) => {
                let d = idx.split.domains.get(di as usize)?;
                let f = idx.split.files.get(d.file as usize)?.elf()?;
                let secs = build::domain_sections(f, d, elf, self.skel.map(|b| b.gnu_ranges_base).unwrap_or(0));
                let sec = if self.src == SRC_TYPES { dwo::contrib(f, d, dwo::S_TYPES) } else { secs.info };
                let unit = Unit::new(sec, self.header, Abbrevs::indexed(secs.abbrev, self.abbrev, &self.slots, self.complete)).ok()?;
                let bases = build::split_bases(unit, secs.addr, self.skel).ok()?;
                Some(View { r: Resolver { unit, secs, bases, src: self.src }, names: build::domain_names(f, d, elf), base: d.base(self.src) })
            }
        }
    }

    /// The resolver alone.
    pub fn resolver<'a>(&'a self, idx: &'a SymIndex, elf: &'a ElfFile) -> Option<Resolver<'a>> {
        self.view(idx, elf).map(|v| v.r)
    }

    /// The virtual base of this unit's section.
    pub fn base(&self) -> u64 {
        self.voff - self.off as u64
    }

    /// A virtual (index) offset in this unit's section as a local one.
    pub fn local(&self, voff: u64) -> usize {
        (voff - self.base()) as usize
    }
}

/// The unit was produced by GCC and has location lists: gdb then keeps function
/// breakpoints at the entry (it trusts the location lists there).
pub fn gnu_with_lists(v: &View<'_>) -> bool {
    if v.r.secs.loc.is_empty() && v.r.secs.loclists.is_empty() {
        return false;
    }
    let Ok(root) = v.r.unit.root() else { return false };
    let Ok(Some(at)) = v.r.unit.attr(root, 0x25) else { return false };
    let Ok(n) = ldb_symbols::attrs::name_ref(v.r, true, at.value) else { return false };
    name_bytes(v.names, n).is_ok_and(|b| b.starts_with(b"GNU "))
}

/// A function name with its template arguments removed (`total<int>` -> `total`), or
/// `None` if it has none. `operator<` and friends are left alone.
pub fn strip_template(b: &[u8]) -> Option<&[u8]> {
    if b.starts_with(b"operator") {
        return None;
    }
    let i = b.iter().position(|&c| c == b'<')?;
    (i > 0).then(|| &b[..i])
}

/// Removes every `<...>` group of a qualified name (`ns::C<int>::f<char>` -> `ns::C::f`).
pub fn strip_templates_all(s: &str) -> String {
    if !s.contains('<') || s.contains("operator") {
        return s.to_string();
    }
    let mut out = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// The components of the nested name of an Itanium-mangled function name
/// (`_ZN2v85Shell13ExecuteSourceE...` -> `["v8", "Shell", "ExecuteSource"]`, `_Z4walkP4item`
/// -> `["walk"]`). `None` for what this small reader does not handle (template arguments,
/// constructors, operators, substitutions other than a leading `St`).
pub fn mangled_components(m: &[u8]) -> Option<Vec<&str>> {
    let r = m.strip_prefix(b"_Z")?;
    let nested = r.first() == Some(&b'N');
    let mut i = 0;
    if nested {
        i = 1;
        while i < r.len() && matches!(r[i], b'r' | b'V' | b'K' | b'R' | b'O') {
            i += 1;
        }
    }
    let mut comps: Vec<&str> = Vec::new();
    if nested && r[i..].starts_with(b"St") {
        comps.push("std");
        i += 2;
    }
    loop {
        let c = *r.get(i)?;
        if c.is_ascii_digit() {
            let mut n = 0usize;
            while i < r.len() && r[i].is_ascii_digit() {
                n = n * 10 + (r[i] - b'0') as usize;
                i += 1;
                if n > 4096 {
                    return None;
                }
            }
            let id = std::str::from_utf8(r.get(i..i + n)?).ok()?;
            comps.push(if id.starts_with("_GLOBAL__N") { "(anonymous namespace)" } else { id });
            i += n;
            if !nested {
                break;
            }
        } else if nested && c == b'E' && !comps.is_empty() {
            break;
        } else {
            return None;
        }
    }
    Some(comps)
}

/// Removes `./` segments and doubled slashes.
pub fn normalize(p: &str) -> String {
    let abs = p.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for c in p.split('/') {
        match c {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    let j = parts.join("/");
    if abs {
        format!("/{j}")
    } else {
        j
    }
}

/// The last `::` component of a name, ignoring `::` inside `<...>` and `(...)`.
pub fn last_component(q: &str) -> &str {
    let b = q.as_bytes();
    let mut depth = 0i32;
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'<' | b'(' => depth += 1,
            b'>' | b')' => depth -= 1,
            b':' if depth == 0 && i + 1 < b.len() && b[i + 1] == b':' => {
                start = i + 2;
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    &q[start..]
}

/// A module's file name for display.
pub fn basename(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_paths() {
        assert_eq!(last_component("ns::C<a::b>::f"), "f");
        assert_eq!(last_component("f"), "f");
        assert_eq!(last_component("std::vector<std::string>"), "vector<std::string>");
        assert_eq!(normalize("/a/./b//c/../d"), "/a/b/d");
        assert_eq!(normalize("./x.c"), "x.c");
    }

    #[test]
    fn mangled_names() {
        fn c(m: &str) -> Option<Vec<&str>> {
            mangled_components(m.as_bytes())
        }
        assert_eq!(c("_ZN2v85Shell13ExecuteSourceEPNS_7IsolateE"), Some(vec!["v8", "Shell", "ExecuteSource"]));
        assert_eq!(c("_ZNK2v88internal4Heap4sizeEv"), Some(vec!["v8", "internal", "Heap", "size"]));
        assert_eq!(c("_Z4walkP4item"), Some(vec!["walk"]));
        assert_eq!(c("_ZN12_GLOBAL__N_16hiddenEi"), Some(vec!["(anonymous namespace)", "hidden"]));
        assert_eq!(c("_ZNSt6vectorIiE9push_backEv"), None);
        assert_eq!(c("_ZNSt3fooEv"), Some(vec!["std", "foo"]));
        assert_eq!(c("_ZN2v84BoxIiE3getEv"), None);
        assert_eq!(c("_ZN2v8C2Ev"), None);
        assert_eq!(c("main"), None);
        assert_eq!(c("_ZN99"), None);
        assert_eq!(c("_ZN"), None);
    }
}
