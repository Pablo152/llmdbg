//! Modules: ELF files with their symbol index, and where they are loaded in the process
//! (from `/proc/<pid>/maps` and each file's program headers).

use crate::elffile::ElfFile;
use crate::index::{basename, FuncHit, InlineLevel, LineLoc, SymIndex};
use ldb_target::MapEntry;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// An ELF file and its index.
pub struct Module {
    pub elf: ElfFile,
    pub index: SymIndex,
    /// Time to read the file and build the index.
    pub load_ms: u128,
    /// Size and modification time of the file when it was read (a rebuilt file is
    /// read again).
    pub stamp: Option<(u64, std::time::SystemTime)>,
}

/// The size and modification time of a file.
pub fn file_stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

impl Module {
    pub fn load(path: &Path) -> Result<Module, String> {
        let t = Instant::now();
        let stamp = file_stamp(path);
        let elf = ElfFile::load(path)?;
        let index = SymIndex::load(&elf)?;
        Ok(Module { elf, index, load_ms: t.elapsed().as_millis(), stamp })
    }

    pub fn from_bytes(path: PathBuf, bytes: Vec<u8>) -> Result<Module, String> {
        let t = Instant::now();
        let elf = ElfFile::from_bytes(path, bytes)?;
        let index = SymIndex::load(&elf)?;
        Ok(Module { elf, index, load_ms: t.elapsed().as_millis(), stamp: None })
    }

    /// The file on disk is still the one indexed.
    pub fn fresh(&self) -> bool {
        self.stamp.is_none() || file_stamp(&self.elf.path) == self.stamp
    }

    pub fn name(&self) -> String {
        basename(&self.elf.path)
    }

    /// One-line description of what symbols the module has.
    pub fn debug_summary(&self) -> String {
        let s = &self.index.stats;
        if s.units == 0 {
            if s.elf_symbols == 0 {
                "no symbols".to_string()
            } else {
                format!("ELF symbols only ({}), no DWARF", s.elf_symbols)
            }
        } else {
            let own = s.units - s.split.resolved();
            let mut x = format!("DWARF: {own} units, {} functions+types, {} inlined calls", s.entities, s.inlines);
            if s.skeleton_units > 0 {
                let sp = &s.split;
                x.push_str(&format!(", split DWARF: {}/{} skeleton units resolved", sp.resolved(), s.skeleton_units));
                if sp.from_dwp > 0 {
                    x.push_str(&format!(" ({} from the .dwp)", sp.from_dwp));
                }
                if sp.failed() > 0 {
                    x.push_str(&format!(", {} without their .dwo", sp.failed()));
                }
            }
            x
        }
    }

    /// How the index was obtained, for `open` and `modules`.
    pub fn index_summary(&self) -> String {
        let c = &self.index.cache;
        match c.status.as_str() {
            "loaded" => format!("index loaded from cache in {} ms ({} MB)", self.load_ms, c.bytes >> 20),
            _ => format!("indexed in {} ms ({} threads)", self.load_ms, self.index.stats.threads),
        }
    }
}

/// A module mapped in the process.
#[derive(Clone)]
pub struct Loaded {
    pub module: Arc<Module>,
    pub path: PathBuf,
    /// Runtime address minus link-time address.
    pub bias: u64,
    /// The runtime range covered by its mappings.
    pub lo: u64,
    pub hi: u64,
    /// The pseudo-file `[vdso]` (read from memory).
    pub vdso: bool,
}

impl Loaded {
    pub fn name(&self) -> String {
        if self.vdso {
            "[vdso]".into()
        } else {
            basename(&self.path)
        }
    }
}

/// What an address is.
#[derive(Clone, Debug, Default)]
pub struct Symbolized {
    pub module: Option<String>,
    pub module_path: Option<String>,
    /// Address minus the module's load bias.
    pub link_addr: Option<u64>,
    pub func: Option<String>,
    /// Runtime start of the function (or symbol).
    pub func_low: Option<u64>,
    pub from_dwarf: bool,
    /// The symbol is data (a variable), not a function.
    pub data: bool,
    pub line: Option<LineLoc>,
    /// Inlined-call chain at the address, innermost first (empty without DWARF).
    pub chain: Vec<InlineLevel>,
}

impl Symbolized {
    /// `func+0x12` or `??`.
    pub fn func_text(&self, addr: u64) -> String {
        match (&self.func, self.func_low) {
            (Some(f), Some(lo)) if !self.from_dwarf && addr != lo => format!("{f}+{:#x}", addr.wrapping_sub(lo)),
            (Some(f), _) => f.clone(),
            _ => "??".to_string(),
        }
    }
}

#[derive(Default)]
pub struct ModuleSet {
    /// Loaded files by path (kept across runs: the next launch reuses them).
    pub cache: HashMap<PathBuf, Arc<Module>>,
    /// Files that could not be loaded (not ELF, unreadable), not retried.
    failed: HashMap<PathBuf, String>,
    /// Modules in the current process, sorted by `lo`.
    pub loaded: Vec<Loaded>,
    /// The main executable (from `open`), loaded before the process exists.
    pub main: Option<Arc<Module>>,
    /// The process's memory map at the last refresh.
    pub maps: Vec<MapEntry>,
}

impl ModuleSet {
    pub fn get_or_load(&mut self, path: &Path) -> Result<Arc<Module>, String> {
        if let Some(m) = self.cache.get(path) {
            if m.fresh() {
                return Ok(m.clone());
            }
            self.cache.remove(path);
        }
        if let Some(e) = self.failed.get(path) {
            return Err(e.clone());
        }
        match Module::load(path) {
            Ok(m) => {
                let m = Arc::new(m);
                self.cache.insert(path.to_path_buf(), m.clone());
                Ok(m)
            }
            Err(e) => {
                self.failed.insert(path.to_path_buf(), e.clone());
                Err(e)
            }
        }
    }

    /// Re-reads the module list from the process's memory map. Returns the modules that
    /// are new since the last refresh. `read_mem` reads process memory (for `[vdso]`).
    pub fn refresh(&mut self, maps: &[MapEntry], read_mem: &mut dyn FnMut(u64, usize) -> Option<Vec<u8>>) -> Vec<Loaded> {
        self.maps = maps.to_vec();
        // A loaded image starts with a mapping of file offset 0 (the first PT_LOAD) and has
        // an executable mapping of the same file inside its load range. Other mappings of
        // a file (a program reading an ELF file with mmap, as sanitizers do) are not images.
        let mut now: Vec<Loaded> = Vec::new();
        let mut added = Vec::new();
        for m in maps {
            if m.offset != 0 || m.path.is_empty() || (m.path.starts_with('[') && m.path != "[vdso]") || m.path.ends_with(" (deleted)") {
                continue;
            }
            let p = PathBuf::from(&m.path);
            // Inside an image of the same file found already: lld packs segments without
            // page alignment of their file offsets, so its code segment's mapping maps
            // file offset 0 too (`0x201000` for a code segment at `0x201760`, offset
            // `0x760`), and is not a second image.
            if now.iter().any(|l| l.path == p && m.start >= l.lo && m.start < l.hi) {
                continue;
            }
            if let Some(l) = self.loaded.iter().find(|l| l.path == p && l.lo == m.start) {
                now.push(l.clone());
                continue;
            }
            let vdso = m.path == "[vdso]";
            let module = if vdso {
                match self.cache.get(&p) {
                    Some(x) => Some(x.clone()),
                    None => read_mem(m.start, (m.end - m.start) as usize).and_then(|b| Module::from_bytes(p.clone(), b).ok()).map(|x| {
                        let x = Arc::new(x);
                        self.cache.insert(p.clone(), x.clone());
                        x
                    }),
                }
            } else {
                self.get_or_load(&p).ok()
            };
            let Some(module) = module else { continue };
            let Some(base) = module.elf.link_base() else { continue };
            let bias = m.start.wrapping_sub(base);
            let (llo, lhi) = module.elf.load_range();
            let lo = (llo & !0xfff).wrapping_add(bias);
            let hi = lhi.wrapping_add(bias);
            let has_code = vdso || maps.iter().any(|x| x.path == m.path && x.exec && x.start >= lo && x.start < hi);
            if !has_code {
                continue;
            }
            let l = Loaded { module, path: p, bias, lo: lo.min(m.start), hi, vdso };
            added.push(l.clone());
            now.push(l);
        }
        now.sort_by_key(|l| l.lo);
        self.loaded = now;
        added
    }

    /// The memory map entry containing `addr` (from the last refresh).
    pub fn mapping(&self, addr: u64) -> Option<&MapEntry> {
        self.maps.iter().find(|m| m.start <= addr && addr < m.end)
    }

    pub fn clear_process(&mut self) {
        self.loaded.clear();
        self.maps.clear();
        // [vdso] differs per process image.
        self.cache.retain(|p, _| p.as_os_str() != "[vdso]");
    }

    pub fn find(&self, addr: u64) -> Option<&Loaded> {
        let i = self.loaded.partition_point(|l| l.lo <= addr);
        if i == 0 {
            return None;
        }
        let l = &self.loaded[i - 1];
        (addr < l.hi).then_some(l)
    }

    /// The main executable's runtime entry, if loaded.
    pub fn main_loaded(&self) -> Option<&Loaded> {
        let m = self.main.as_ref()?;
        self.loaded.iter().find(|l| Arc::ptr_eq(&l.module, m) || l.path == m.elf.path)
    }

    /// Symbolizes `addr` (looked up as `lookup`, which is `addr - 1` for return
    /// addresses). Before the process exists, addresses of the main executable are
    /// link-time addresses (bias 0).
    /// An address in no module: in an anonymous executable mapping it is code generated at
    /// run time (a JIT such as V8's), shown as module `[jit]`.
    fn anonymous_code(&self, addr: u64) -> Symbolized {
        match self.mapping(addr) {
            Some(m) if m.exec && (m.path.is_empty() || m.path.starts_with("[anon")) => Symbolized {
                module: Some("[jit]".into()),
                module_path: Some(format!("anonymous executable mapping {:#x}-{:#x}{}", m.start, m.end, if m.path.is_empty() { String::new() } else { format!(" {}", m.path) })),
                ..Default::default()
            },
            _ => Symbolized::default(),
        }
    }

    pub fn symbolize(&self, lookup: u64) -> Symbolized {
        let (module, bias, name, path) = match self.find(lookup) {
            Some(l) => (l.module.clone(), l.bias, l.name(), l.path.display().to_string()),
            None if self.loaded.is_empty() => match &self.main {
                Some(m) => (m.clone(), 0, m.name(), m.elf.path.display().to_string()),
                None => return Symbolized::default(),
            },
            None => return self.anonymous_code(lookup),
        };
        let la = lookup.wrapping_sub(bias);
        let mut s = Symbolized { module: Some(name), module_path: Some(path), link_addr: Some(la), ..Default::default() };
        if let Some(FuncHit { name, low, die, data }) = module.index.function_at(&module.elf, la) {
            s.func = Some(name);
            s.func_low = Some(low.wrapping_add(bias));
            s.from_dwarf = die.is_some();
            s.data = data;
        }
        s.line = module.index.line_at(&module.elf, la);
        s.chain = module.index.inline_chain(&module.elf, la);
        s
    }
}

/// The notes `open` adds about the index: split-DWARF units whose `.dwo` file is missing
/// or does not match (with up to two examples), and a cache entry that was refused.
pub fn split_notes(m: &Module, d: &mut crate::out::Doc) {
    let sp = &m.index.stats.split;
    if sp.failed() > 0 {
        let mut why = Vec::new();
        if sp.missing > 0 {
            why.push(format!("{} not found", sp.missing));
        }
        if sp.mismatched > 0 {
            why.push(format!("{} with another DWO id (rebuilt since?)", sp.mismatched));
        }
        if sp.unreadable > 0 {
            why.push(format!("{} unreadable", sp.unreadable));
        }
        d.note(format!(
            "warning: {} of {} split-DWARF units have no usable .dwo file ({}): their code is named from the ELF symbol table, without inlined frames or variables (file:line still works)",
            sp.failed(),
            sp.skeletons,
            why.join(", ")
        ));
        for e in sp.examples.iter().take(2) {
            d.note(format!("  e.g. {e}"));
        }
    }
    if m.index.cache.status == "rebuilt" {
        if let Some(r) = &m.index.cache.reason {
            d.note(format!("the cached index was refused ({r}) and rebuilt"));
        }
    }
}
