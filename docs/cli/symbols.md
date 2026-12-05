# symbols: index cache, split DWARF, code without DWARF

`ldb open` reads the program's DWARF and ELF symbols into an index; shared libraries are
indexed when they load.

## The index cache

The symbol index is cached on disk by build ID (`LDB_INDEX_CACHE`): a later `open` of the
same binary reads it in place (`index loaded from cache in 12 ms (1001 MB)`). The first
`open` of a binary builds it (d8: 2-3 s on 32 threads; a 1.2 GB kernel: 1.5 s); later
opens read it in place (10-40 ms).

| Environment | Meaning |
| --- | --- |
| `LDB_INDEX_CACHE` | Directory of the symbol index cache (default `$XDG_CACHE_HOME/llmdbg/index`, else `~/.cache/llmdbg/index`); `off` disables it. One file per binary build ID (and split DWARF files), about 1 GB for d8. |
| `LDB_INDEX_MEM_MB` | Records an index build may hold in memory before spilling sorted runs to disk (default 2048). |
| `LDB_INDEX_THREADS` | Threads that build an index (default: all CPUs). |
| `LDB_INDEX_VERIFY` | `1`: check every table's checksum and order when a cached index is opened (slow for large binaries; the header, bounds, build ID and split files are always checked). |

## Split DWARF

Split DWARF (`-gsplit-dwarf`) is read from the `.dwo` files (found from each skeleton
unit's name and compilation directory, else next to the binary) or from a
`<binary>.dwp` package:

```
opened /v8/out/d8/d8 (PIE executable, DWARF: 1823 units, 1378419 functions+types, 3235989 inlined calls, split DWARF: 1627/1627 skeleton units resolved; indexed in 3141 ms (32 threads)); not started
```

A `.dwo` file that is missing or holds another unit (its DWO id differs: rebuilt since) is
reported, with up to two examples; that code is then named from the ELF symbol table:

```
warning: 1 of 1 split-DWARF units have no usable .dwo file (1 not found): their code is named from the ELF symbol table, without inlined frames or variables (file:line still works)
  e.g. p1-prog.dwo: not found (tried /work/p1-prog.dwo)
```

## Code without full debug information

- Code with no DWARF is named from the ELF symbol table; its frames show the module
  instead of file:line. `ldb find` locates data in it by value (`ldb help find`).
- A function whose unit was built with line tables only (`-gmlt`, `-g1`, Chromium's
  `symbol_level=1`) has file:line but no variables: `args`/`locals` say so (error
  `unavailable`). Breakpoints on qualified names still work there (`ldb help breakpoints`).
- C++ names known only from ELF symbols (libraries without debug info) are shown as their
  nested name when the mangling is a plain one (`v8::internal::Heap::CollectGarbage`);
  others (templates, constructors, operators) stay mangled. No full demangler yet.

## `modules` (sharedlibrary)

**`modules`** — loaded modules: range, load bias, what symbols they have (DWARF, ELF
symbols only, split-DWARF units resolved and missing) and index time (or the time to load
the cached index).

## Limits

- Split DWARF: type units in a `.dwp` package and `DW_FORM_ref_addr` references between
  units of a package are not resolved; a `.dwo` file changed after indexing makes that
  unit's variables unavailable until the next `open` (which re-indexes). Split units keep
  only the declarations and types their functions and variables refer to, so a cast to a
  type no function or variable of that unit uses is not found by name.
- Compressed debug sections: zlib only; zstd sections are skipped with a warning.
- File:line breakpoints scan the line-table headers of every unit (about 0.1 s on d8 and
  on a kernel).
