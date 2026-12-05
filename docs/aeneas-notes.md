# Aeneas notes for core crates

What Charon and Aeneas, at the commits pinned in `tools/aeneas` (Charon
`c15e066e`), did with the Rust in the core crates. Everything below was
observed while writing a crate or in small test crates written to isolate a
failure. If something isn't recorded here, it hasn't been tested. For the
proof side see `docs/proof-guide.md`.

## Writing core Rust: checklist

Merged from the per-crate sections below (each rule names where it was
found). Following these, the twelve crates of `core/GATED` translate together
with no error, no `axiom` and no `sorry`.

Structure

- Plain `while`/`loop` with an index; no iterators, closures or trait objects.
- At most one loop per function. If the function does anything fallible
  (`?` or `return`) before the loop, move the loop into its own function whose
  body starts with it (elf `find_section_named`, line `uint_le_bytes`).
- Loops carry and return values without borrows (indices, offsets, plain
  structs); take sub-slices after the loop (elf `build_id_in`).
- Structs that hold `&'a [u8]` are `Copy` and passed by value (`self`, not
  `&self`) into functions with loops.
- Keep functions small. Never put `?` (or other early exits) inside an
  `if`/`match` arm that binds or assigns variables used later
  (`let (a, b) = if c { (f()?, g()?) } else { .. }`, `if v >= 5 { pos += 2 }`):
  Aeneas copies the whole rest of the function into each branch and error
  path (cfi `cie_at` 342 KB of Lean; line `parse_header` 1,000 lines that
  `step*` could not finish). Put the branchy read in its own function
  returning a tuple.
- No long `if`/`else if` chains (about 30 arms broke the Lean
  pretty-printer in cfi; long ones are slow to prove): a flat `match` on
  `const` patterns.
- Loops that advance by a decoded amount check `if next <= off { return
  Err(NoProgress) }` so termination is visible in the loop body.
- Check bounds once with `read::range_end`, then index at constant offsets
  from the checked base. Use `checked_add`/`checked_mul` for anything sized
  by input, also where 64-bit `usize` would make overflow impossible (proofs
  hold for 32-bit `usize`).
- A private helper must be total on its own: do not rely on the caller's
  check (line `special`); pass the checked value or check again. Nor on a
  struct's constructor invariant: the Lean function takes any value of the
  struct (cfi `restore_state`, `EhFrameHdr::entry`; x86 `vex`, `finish`).
- Do not `match` directly on an array element holding a data enum
  (`match s.rules[s.slot] { .. }`): Aeneas drops the function body and writes
  `sorry`. Copy the element into a local first (unwind).
- Do not branch right after borrowing a slice out of a `Copy` struct of
  slices in the same function (`let h = f(name_bytes(secs, n)?); let b = if
  .. { .. }`): Aeneas `Could not match the contexts`. Move the borrowing call
  into a helper returning a plain value (symbols `name_hash`).

Names and impls

- At most one `impl From<X> for Error` per crate when the source types share
  a last path segment (`read::Error`, `leb128::Error`): Aeneas names impls by
  it and fails on the clash. Map the other with a function and a `match`.
- Do not name functions `cont` or `done` (clash with `ControlFlow.cont` in
  loop bodies; expr), nor variables `rec` (ambiguous pattern; symbols).
- Write comparisons and `||`/`&&` inline in the `if`/`match` arm; binding
  them to a `let` makes a `Prop` and Lean fails with `Decidable` (line,
  expr).
- Derive `PartialEq` only on types without `Option` fields (it brings in an
  axiom for `Option::eq`); write it by hand or use `has_x: bool` + `x`. Not
  on wide structs either (40 fields broke the Lean pretty-printer; 19 were
  fine; symbols).
- Never use `!=` on non-primitive types, nor `bool != bool`: in a merged
  translation it brings in the unmodelled `PartialEq::ne`
  (`axiom Bool.Insts.CoreCmpPartialEqBool.ne`, expr). `==` and derived `eq`
  are fine.
- `const` values written as literals, not arithmetic (`1024 + 144 * 32`
  becomes a fallible `Result`).

Standard library

- Avoid: `Result::is_err` (use `!is_ok()`), `Result::ok`, `==` on `Result`,
  `[u8] == [u8; N]`, `Option::copied`, `usize::try_from` (use
  `read::usize_from_u64`), `#[derive(Debug)]` reaching the translation
  (excluded by `check.sh`). Untried, so avoided: `copy_from_slice`,
  `copy_within`, `saturating_sub`, `RangeInclusive::contains`, signed
  `wrapping_*`.
- Known to work: see "Standard-library items" and the per-crate lists below.

## Commands

`scripts/check.sh` is the recipe. By hand, from the repository root:

```sh
export PATH=$HOME/.cargo/bin:$HOME/.elan/bin:$PATH
tools/aeneas/charon/bin/charon cargo --preset=aeneas \
  --merge-crates --merged-crate-name ldb_core \
  --exclude '{impl core::fmt::Debug for _}' \
  --dest-file <scratch>/ldb_core.llbc -- -p ldb-bytes -p ldb-elf \
  -p ldb-inflate -p ldb-line -p ldb-dwarf -p ldb-x86 -p ldb-cfi -p ldb-expr
flock <lock file> taskset -c 0-7 \
  tools/aeneas/bin/aeneas -backend lean -dest <scratch>/lean <scratch>/ldb_core.llbc
python3 scripts/split_generated.py <scratch>/lean/LdbCore.lean <scratch>/gen
```

Aeneas writes `<scratch>/lean/LdbCore.lean` (file name from the LLBC file
name, namespace `ldb_core` from `--merged-crate-name`); the splitter cuts it
into `<scratch>/gen/<Crate>.lean`, the files of `proofs/Generated/` (see
"Scaling the translation", "Adopted"). `check.sh` passes one `-p` per package
listed in `core/GATED` (one name per line), so a crate under construction
enters the translation only once it is added there. It runs Aeneas on the
first 8 CPUs it may use and holding an exclusive lock on a file shared by all
checkouts on the machine (`AENEAS_CPUS`, `AENEAS_LOCK`; see the top of
`check.sh`).

- `--dest` still works but prints a deprecation warning; use `--dest-file`.
  Without either, Charon writes `<crate>.llbc` into the current directory
  (ignored by `.gitignore`).
- Charon reads extra options from `[package.metadata.charon]`, but only in
  `./Cargo.toml`. From the repository root that is the virtual workspace
  manifest, which has no `[package]`, so the options are on the command line
  in `check.sh`, and the core crates' `Cargo.toml` files carry none.
- `--exclude '{impl core::fmt::Debug for _}'` leaves every `Debug` impl out:
  derived `Debug` for larger enums and for structs with slice fields calls
  formatting functions Aeneas has no model for (see below).
- The generated Lean can be checked without touching `proofs/` by pointing
  `LEAN_PATH` at the already-built packages:
  `LEAN_PATH=<proofs/.lake/packages/*/.lake/build/lib/lean joined by :>:tools/aeneas/backends/lean/.lake/build/lib/lean elan run leanprover/lean4:v4.36.0 lean <file>.lean`,
  or from `proofs/`, `lake env lean <file>.lean`. The per-crate files
  `LdbBytes.lean` and `LdbElf.lean` of the earlier layout both checked this
  way, also when generated with `-loops-to-rec`.

## Several core crates, one translation

Charon translates one crate at a time, and Aeneas produces one Lean namespace
per LLBC file. What each way of handling the path dependency `ldb-elf` ->
`ldb-bytes` gave, all tried on this repository or a two-crate test workspace:

| Approach | Result |
| --- | --- |
| Translate `ldb-elf` alone, default options | `ldb_bytes::read` functions become Lean `axiom`s; `ldb_bytes::read::Error` is declared again as `ldb_elf.ldb_bytes.read.Error`. |
| `include = ["ldb_bytes::read"]` (the former setting) | Self-contained, no axioms, but `LdbElf.lean` holds a second copy of every `ldb_bytes.read` definition, in the `ldb_elf` namespace. Proofs about `ldb_bytes.*` do not apply to it. |
| `opaque = ["ldb_bytes"]` + `aeneas -split-files` + hand-written `TypesExternal.lean`/`FunsExternal.lean` that only `import Generated.LdbBytes` | Builds, and `ldb_elf.parse_file_header` then uses the real `ldb_bytes.read.u32_le` from `Generated.LdbBytes` (checked with `getUsedConstants`; `#print axioms` shows only the standard three). It works because the external templates name items by their full Rust path at the root namespace, which is exactly the name the dependency's own translation uses. The glue is two fixed import-only files per crate pair. But it only works while the dependent crate never looks inside the dependency's types: an opaque type has no fields or variants, so `p.x` or `match e { E::One => .. }` on a dependency type fails with Aeneas `Unexpected error`. Making the types transparent (`include = ["a::P", "a::E"]` next to `opaque = ["a"]`) declares them again as `b.a.P`, a different Lean type from `a.P`, so the external functions no longer fit without per-type conversion glue and transported theorems. Not usable for `ldb-dwarf` on `ldb-bytes`, `ldb-unwind` on `ldb-dwarf`, and so on. |
| `charon cargo --merge-crates -- -p ldb-bytes -p ldb-elf` (chosen) | Charon translates each selected package as the local crate and merges the results, keeping the local version of each item (Charon `export/multi_crate.rs`). One LLBC, one Lean file, each item once under its Rust path: `ldb_core.ldb_bytes.read.u32_le`, called directly by `ldb_core.ldb_elf.*`. No axioms, no glue. In the test workspace, crate `b` constructing crate `a`'s struct and matching on its enum translated without trouble. The `ldb_bytes.leb128` and `ldb_bytes.read` bodies are textually identical to those of the per-crate translation (only the namespace prefix differs), so the LEB128 proofs carried over by renaming the namespace. |

No option was found in Aeneas for importing the Lean of another translation:
`-split-files` only splits types from functions (`Types.lean`, `Funs.lean`,
plus `*External_Template.lean` when there are external items), and there is no
per-module split. Aeneas's own test suite (`tools/aeneas/tests`) has no
multi-crate case; Charon's has three `--merge-crates` tests
(`charon/tests/cargo.rs`). `--merge-crates` was added to Charon on 2026-11-19,
two weeks before the pinned commit, so it is young.

Measured at the pinned commits on a 32-core machine:

| Translation | Lean lines | Charon | Aeneas (wall / CPU) | `lake env lean` on the file |
| --- | --- | --- | --- | --- |
| `ldb-bytes` + `ldb-elf` | 4,470 (186 KB) | ~1.5 s | 5.7 s / 25 s | 3.0 s, 1.7 GB |
| `ldb-bytes` + 8 renamed copies of `ldb-elf` (scaling test) | 31,050 (1.3 MB) | 3.0 s | 16 s / 232 s | 12.9 s, 2.6 GB |

| all five core crates (`core/GATED` on 2026-12-02) | 20,820 (approx. 900 KB) | ~2 s | ~22 s / ~2 min | see `docs/PRD.md` Status |
| all eight core crates (`core/GATED` later on 2026-12-02) | 39,128 (1.7 MB) | ~4 s | 73-78 s / 320 s, 4.9 GB peak | 32 s, 2.8 GB |
| all ten core crates (`core/GATED` on 2026-12-04, adding `ldb-unwind` and `ldb-symbols`) | 51,858 (2.2 MB) | ~6 s | 86-104 s / 680 s, 5.9 GB peak | 45 s, 3.3 GB (`lake build Generated`) |
| all twelve core crates (`core/GATED` on 2026-12-05, adding `ldb-scope` and `ldb-fmt`) | 74,558 (3.1 MB) | 8.5 s / 24 s, 0.2 GB | 116-139 s / 1,509-1,987 s, 6.2 GB peak (default, 32 domains); 40-44 s / 191-207 s, 5.4-5.6 GB on 8 CPUs | 55-59 s / 73-77 s, 3.7-3.8 GB; 50-61 s in `lake build` |

Aeneas runs one OCaml domain per CPU it is allowed to use, and on this
machine the default (32) is the slowest setting: the twelve-crate translation
is 110-116 s of work on one domain and 40-44 s on 8 CPUs, which `check.sh`
uses since 2026-12-05. See "Scaling the translation".

All ten crates (adding `ldb-unwind` and `ldb-symbols`, each tried before only
with the eight gated crates, never with each other) translate together with no
error, no `axiom` and no `sorry`, with no change to either crate: every line
of the eight-crate `LdbCore.lean` occurs in the ten-crate one, and every
existing proof built unchanged on it.

All twelve crates (adding `ldb-scope` and `ldb-fmt`, each tried before only
with the ten gated crates, never with each other) translate together with no
error, no `axiom` and no `sorry`, with no change to either crate, and every
existing proof built unchanged on the new `LdbCore.lean` (2026-12-05, from an
empty `proofs/.lake/build`). Against the eight-crate translation of git
`HEAD`, each of the eight crates' declarations is unchanged; those of `ldb-x86`
come in a different order (same 131 declarations): Aeneas orders declarations
across the whole merged crate, and `ldb-unwind` uses `ldb-x86`.

Aeneas is deterministic: two runs on the same LLBC gave byte-identical Lean
(2026-12-04, ten crates; 2026-12-05, twelve crates, also on 4, 8, 16 and 32
CPUs and with `-sequential`), and Charon gave a byte-identical LLBC twice from
the same sources. `scripts/check.sh` relies on this to skip Aeneas and the
split when the LLBC, the Aeneas binary and its command line, the splitter
(`scripts/split_generated.py`) and the checked-in Lean all match the hashes
recorded in `proofs/Generated/LdbCore.cache` by `--update`.

All eight crates (adding `ldb-x86`, `ldb-cfi`, `ldb-expr`, which had each been
tried only merged with the first five) also translate together with no error,
no `axiom` and no new merge-only clash (no `!=` on non-primitive types and no
function named `cont`/`done` in any of them), and every existing proof built
unchanged on the new `LdbCore.lean`.

All five crates translated together: no Aeneas error, no `axiom`, and no
Lean name clash. Each crate's items live under their own crate path
(`ldb_core.ldb_line.Error`, `ldb_core.ldb_dwarf.Error`, two `consts`
modules), so equal Rust names in different crates do not meet. The
`ldb-bytes` + `ldb-elf` part of the output is unchanged by the merge: every
line of the earlier two-crate `LdbCore.lean` occurs, in order, in the
five-crate one, and the existing proofs built unchanged.

## Scaling the translation

Experiments of 2026-12-04 and 2026-12-05 on the development host (16 cores,
32 threads, 19 GB, WSL2) at the pinned commits, with the twelve crates of
`core/GATED` (74,558 Lean lines). Wall, CPU (user + system) and peak RSS
from `/usr/bin/time -v`; "load" is the 1-minute load average before the run.
Other agents' jobs ran during some of them (a 6-job C++ build on 12-04);
loads of 5-18 with nothing else running are the decay of the previous
experiment. The scripts were kept in a scratch directory. Options 1 and 3
were adopted on 2026-12-05 (last subsection, "Adopted", with the measurements
after the change); everything before it describes the pipeline before then:
one Aeneas run on all CPUs and one module, `Generated.LdbCore`.

### Where the cost is

| Stage | Wall | CPU | Peak | Load |
| --- | --- | --- | --- | --- |
| Charon, merged run | 8.5 s | 24 s | 0.2 GB | 0.2 |
| Aeneas, default | 116 s (139 s on 12-04) | 1,509 s (1,987 s) | 6.2 GB | 0.9 (0.8) |
| `lake env lean` on `LdbCore.lean` | 59 s (55 s) | 73 s (77 s) | 3.7 GB (3.8 GB) | 12 (18) |
| `check.sh --update --no-cache` from an empty `proofs/.lake/build` | 328 s: `cargo test` 78 s, translation 106 s, `lake build` 143 s (`Generated.LdbCore` 50 s, then 83 proof and axiom-check modules, 427 s summed) | | | 2.7 |

Growth (table above): 39k lines (eight crates), 52k (ten), 75k (twelve) in
three days; Aeneas peak 4.9, 5.9, 6.2 GB; the Lean check 32, 45, 55-59 s and
2.8, 3.3, 3.7 GB. Every core change reruns Aeneas on all crates and changes
`Generated.LdbCore`, which every proof imports (through
`Proofs.Common.Basic`), so every proof module is rebuilt: summed build time
per crate's proofs on 12-04 was Common 10 s, `ldb-bytes` 23 s, `ldb-elf` 33 s,
`ldb-inflate` 33 s, `ldb-line` 47 s, `ldb-x86` 53 s, `ldb-dwarf` 82 s,
`ldb-cfi` 93 s, `ldb-expr` 95 s. Both costs scale with the whole core and all
proofs, not with the change.

### 1. Fewer Aeneas domains (one flag, no pipeline change)

Aeneas runs a pool of `Domain.recommended_domain_count` OCaml domains, which
follows the CPU affinity (under `taskset -c 0-3` the process has 8 threads,
under `0-15` 32). Same LLBC, output byte-identical in every run:

| CPUs | Wall | CPU | Peak | Load |
| --- | --- | --- | --- | --- |
| 32 (default) | 116 s; 139 s | 1,509 s; 1,987 s | 6.2 GB | 0.9; 0.8 |
| 16 (`taskset -c 0-15`) | 53.5 s | 338 s | 5.6 GB | 3.1 |
| 8 (`taskset -c 0-7`) | 40.4 s; 44.2 s | 191 s; 207 s | 5.4 GB; 5.6 GB | 6.2; 7.8 |
| 4 (`taskset -c 0-3`) | 44.1 s; 47.1 s | 141 s; 154 s | 5.0 GB; 4.9 GB | 6.0; 2.2 |
| 1 (`-sequential`) | 109.9 s; 115.9 s | 110 s; 116 s | 3.7 GB | 4.7; 5.3 |

The work is about 110 s on one domain; past 4-8 domains the extra ones cost
more than they bring, and with 32 the CPU time is 14-18 times the work. The same
holds for small runs (`ldb-fmt` alone, below: 23-26 s and 376-509 s CPU on 32
CPUs, 9-11 s and 46-56 s CPU on 8). Running Aeneas under `taskset -c 0-7`
would cut the translation stage by about 70 s and its CPU by 1,300 s, which
also matters to the agents sharing the machine. It does not change how the
cost grows.

### 2. Aeneas `-split-files`

The pinned Aeneas has no per-module or per-declaration output (`-help`;
`Translate.ml`: with `-split-files` the files are `Types`, `Funs`, the
`TypesExternal`/`FunsExternal` templates when there are external items, and
optionally the decreases clauses and a library entry file). On the twelve
crates: `Types.lean` 2,480 lines, `Funs.lean` 72,102; Aeneas 193 s, 2,915 s
CPU, 6.7 GB (load 20-25); `lake build`: `Types` 9.3 s, then `Funs` 62 s (it
imports `Types`), 78 s wall, 3.8 GB. Slower than one file, nothing gained.

### 3. One Lean module per crate, cut from the merged translation

A script (150 lines of Python) cuts `LdbCore.lean` into one module per
crate. Each declaration starts with its doc comment (`/-- [path]`), so it is
a block; a block belongs to the crate prefix of the name it declares
(`ldb_fmt.render.step`), the one standard-library instance
(`Slice.Insts.CoreCmpPartialEqSlice`) goes to a `Std` module, and each module
imports the modules of the crates its blocks mention. The crate graph read
from the Lean is acyclic (`LdbFmt` imports
`LdbBytes` and `LdbDwarf`; `LdbScope` imports `LdbBytes`, `LdbDwarf`,
`LdbLine`, `LdbSymbols`; `LdbElf` only `LdbBytes`). Module sizes: `LdbFmt`
15,717 lines, `LdbSymbols` 10,403, `LdbDwarf` 9,663, `LdbExpr` 9,164,
`LdbScope` 7,163, `LdbCfi` 5,567, `LdbX86` 4,249, `LdbLine` 4,028, `LdbElf`
3,818, `LdbUnwind` 2,896, `LdbInflate` 2,274, `LdbBytes` 731.

Two problems, both solved in the script:

- `@[discriminant isize]` (64 enums) makes an anonymous instance at the root
  namespace, numbered per environment (`instDiscriminantErrorIsize_2`). Two
  sibling modules pick the same name, and a module importing both fails:
  `environment already contains 'instDiscriminantErrorIsize_2' from
  GenSplit.LdbDwarf`. Declaring the type inside another namespace does not
  help (the attribute elaborates the instance at the root). The script
  writes out what the attribute generates, `T.read_discriminant` and an
  instance named `T.instDiscriminant`. No proof names the instance; the
  cleaner fix is to name it in the attribute
  (`tools/aeneas/backends/lean/Aeneas/Data/Discriminant.lean`, one line).
- Aeneas orders declarations across the whole merged crate, so adding a crate
  can reorder another crate's (`ldb-x86`'s, when `ldb-unwind` came in). The
  script orders each crate's blocks by a topological sort of their references
  to each other, ties broken by name. With that, the modules of the eight
  crates cut from the eight-crate translation (git `HEAD`) are byte-identical
  to those cut from the twelve-crate one: a module changes only when its own
  crate's Lean does. Lean rejects a wrong order, so the sort cannot hide an
  error.

Measured (12-05, load 2.4, nothing else running), `lake build` of the 13
modules from scratch: 28.5 s wall, 96 s CPU (34.5 s on 12-04 next to the C++
build), against 50-61 s for the single module. Largest Lean process 1.9 GB
against 3.7 GB; at most 7 Lean processes at once, and memory in use on the
machine rose by 2.8 GB (the imports are memory-mapped and shared). Module
times: `LdbExpr` 22 s (most of it the derived `PartialEq` of the 66-variant
`Op`), `LdbFmt` 9.5 s, `LdbDwarf` 7.4 s, `LdbSymbols` 5.5 s, `LdbX86` 4.7 s,
the others under 4 s; the critical path is `LdbBytes`, `LdbExpr`,
`LdbUnwind`. Rebuilds: an edit to `LdbFmt.lean` rebuilt that module only
(9.7 s); a comment appended to `LdbBytes.lean` rebuilt that module only, not
its importers; a definition added to `LdbBytes.lean` rebuilt all twelve (25.6 s).

What it buys on the proof side, once each crate's proofs import their crate's
module instead of `Generated.LdbCore`: a change to `ldb-fmt` rebuilds one
10 s module and no existing proof, instead of 50-61 s plus every proof module
(427-470 s CPU); a change to `ldb-bytes` still rebuilds everything. What it
needs: the script in the gate after Aeneas, `check.sh`'s file globs and cache
hash extended to a subdirectory (`proofs/Generated/LdbCore/*.lean`), and the
proofs' imports changed crate by crate (a `Generated.LdbCore` module that
imports all crate modules keeps the existing imports working meanwhile). It
leaves Aeneas as it is: one run over the whole core on every core change.

### 4. One Aeneas run per crate

Two ways to translate one crate and link it to the other crates' modules,
both tried on `ldb-fmt` and `ldb-scope`, the two newest crates:

- a. Only the crate as a package (`charon cargo --merge-crates
  --merged-crate-name ldb_core ... -- -p ldb-fmt`): Charon makes the crates
  below foreign (its default `Foreign` opacity: enums and structs whose
  fields are all public keep their definition; functions, constants and
  other structs only their signature), and names stay
  `ldb_core.ldb_dwarf...` since the merged crate name is the same. Aeneas
  makes the foreign functions `axiom`s, which are dropped with the copies of
  the lower types, and the module imports the lower crates' modules instead.
  Two things change the crate's own Lean and had to be undone: a foreign
  constant becomes `axiom ldb_dwarf.consts.DW_TAG_array_type : Result Std.U64`
  and the code that reads it becomes `let i ← DW_TAG_array_type; if tag = i`
  (the real one is a `def ... : Std.U64`), so lower constants need
  `--include` (`ldb_dwarf::consts`, `ldb_symbols::REF_UNIT`, ...); and a
  lower struct with private fields is opaque, which changes names: in the
  merged run Aeneas calls the method `LineProgram::header`
  `ldb_line.LineProgram.impl.header` because of the field `header`, in the
  `ldb-scope` run it is `ldb_line.LineProgram.header`, and the linked module
  fails with `Type mismatch` (it also passes the struct whole into loops
  where the merged run splits it into fields). With `--include` for the
  constants and for `ldb_line::LineProgram`, both crates' declarations are
  byte-identical to the merged translation's (804 and 446 declarations,
  same order after the sort of option 3; the only other difference is the
  `noncomputable section` Aeneas adds when there are axioms), and both
  modules build against the modules of option 3. The include list can be
  read off a first run's axioms (`axiom X : Type` and `rust_const`), but it
  is one more thing to keep right. Cost on 8 CPUs: `ldb-fmt` Charon 4.0 s,
  Aeneas 8.7-10.7 s, 46-56 s CPU, 0.9 GB, 16,022 lines; `ldb-scope` Charon
  1.9 s, Aeneas 4.2 s, 20 s CPU, 0.55 GB, 8,058 lines.
- b. The crate and its dependencies as packages, with `--start-from
  ldb_fmt`: Charon translates what the crate reaches, all of it local, so
  nothing is opaque and names are those of the merged run. The crate's
  declarations are byte-identical to the merged translation's, and every
  declaration of a lower crate in the output (98 for `ldb-fmt`, 301 for
  `ldb-scope`) occurs verbatim in that crate's module, so the copies can be
  dropped after a mechanical check and no include list is needed. The price
  is translating them again: `ldb-fmt` 18,220 lines for 15,717 of its own,
  Aeneas 12.5 s, 55 s CPU, 1.8 GB on 8 CPUs; `ldb-scope` 14,542 for 7,163,
  10.6 s, 45 s CPU, 1.9 GB.

Either way a change to a leaf crate reruns Aeneas on that crate only (about
10 s on 8 CPUs instead of 40-44 s), the runs are independent and can run
side by side, and the peak is that of the largest crate. A change to a crate
below reruns every crate above it (in b. their LLBC contains its bodies; in
a. the signatures and source positions of what they use): for `ldb-bytes`, all twelve runs, more
work in total than one merged run. The gate would need a Charon run and a
cache record per crate. The dropped copies are not trusted: Lean checks each
module against the real lower modules, so a mismatch fails the build (as the
`LineProgram.header` one did).

`--opaque` on a crate inside the merged run hides its types' fields as well,
which fails as soon as a crate above reads one (the `opaque = ["ldb_bytes"]`
row of "Several core crates, one translation"), so it was not tried again.

### Recommendation

Option 3: one Lean module per crate, cut from the one merged translation, with
the discriminant instance named in the attribute; and run Aeneas on 8 CPUs
(option 1) at the same time, since it is a flag. Option 3 removes the cost that
grows fastest, rebuilding every proof on every core change, and halves the
Lean check's wall time and largest process, while keeping the merged
translation as the single source, so the question of whether separately
translated crates agree does not arise. On 8 CPUs the merged Aeneas run is
40-44 s and 5.4-5.6 GB for 75k lines (3.7 GB sequentially), which leaves
room for the core to double on this machine. If it stops fitting, option 4b
produces the same modules from per-crate runs, so the proofs and the module
layout do not change again.

### Adopted (2026-12-05)

Options 1 and 3, in `scripts/check.sh`:

- Aeneas runs under `taskset -c` on the first 8 CPUs the gate may use
  (`AENEAS_CPUS`, default 8; unpinned when there are no more CPUs than that
  or no `taskset`): the pinned Aeneas has no option for the number of
  domains. Every Aeneas run of the gate holds an exclusive `flock` on a lock
  file shared by every checkout on the machine, since other agents translate
  at the same time and two runs together can exhaust the 19 GB:
  `/tmp/claude-1000/s/289070324223/scratchpad/aeneas.lock` (the agents' shared
  scratch directory) when that directory exists and is writable, otherwise
  `target/aeneas.lock` in the checkout (`AENEAS_LOCK` overrides both). The
  stage prints Aeneas's time, the CPUs and the wait for the lock. Two gates
  started 12 s apart: the second printed that it was waiting, waited 25.8 s,
  then ran its 37 s; both passed.
- `scripts/split_generated.py` (standard-library Python 3, 0.14 s) cuts
  Aeneas's `LdbCore.lean` into `proofs/Generated/<Crate>.lean` (module
  `Generated.<Crate>`, `ldb_bytes` gives `LdbBytes`) and `Std.lean` for
  declarations of standard-library items (today one trait impl,
  `Slice.Insts.CoreCmpPartialEqSlice`, which no crate uses). There is no
  `Generated.LdbCore` module any more. The rules are those of the experiment:
  a block is a declaration's doc comment up to the next one (a `mutual` group
  with the accessors after it is one block); the crate named in the doc
  comment's Rust path owns it (`/-- [ldb_fmt::...]`, `/-- Trait
  implementation: [ldb_cfi::{impl ...}]`), which also places a crate's impl
  for a standard-library type whose Lean name does not start with the crate;
  a module imports (`public import`, sorted) the modules owning the
  declarations its blocks name (outside comments and strings, longest
  declared prefix), and the script fails on a cycle; each module's blocks are
  in a topological order of their references to each other, ties broken by
  name; `@[discriminant T]` and `@[discriminant T [v, ..]]` are replaced by
  what the attribute generates, `<type>.read_discriminant` (same name and
  shape as the attribute's) and an instance named `<type>.instDiscriminant`
  (64 enums; no proof names the instance). `tools/aeneas` is unchanged. The
  script checks that the modules hold every block exactly once, and fails on
  anything it does not recognise (a top-level `open`/`set_option`/`section`
  in the namespace, another form of the discriminant attribute, a block
  without a Rust path), so a change in Aeneas's output stops the gate instead
  of being cut wrongly. Its tests, `scripts/test_split_generated.py` (26 unit
  tests on inputs in Aeneas's format: ownership, imports, order under
  shuffled input and added crates, `mutual` groups, enums with parameters,
  explicit values and multi-line constructors, declaration headers over
  several lines, and every failure), run in the gate's stage "splitter
  tests" on every run. Run over the 117 expected outputs in
  `tools/aeneas/tests/lean`, it split 102 and refused the other 15 with a
  message (multi-file outputs without a `namespace`, one file that is not a
  `module`).
- Translation cache: `proofs/Generated/LdbCore.cache` also records the
  splitter's SHA-256 and command line, and the output hash covers every
  `.lean` file under `proofs/Generated` (recursively), so a hit skips Aeneas
  and the split, and a changed splitter or an edited, stale or extra file
  reruns them and fails the diff (checked: a stray
  `proofs/Generated/Sub/Extra.lean` reran Aeneas and failed with
  "proofs/Generated is stale").
- Proofs: `Proofs.Common.Basic` imports `Aeneas` instead of
  `Generated.LdbCore` (nothing in `Proofs.Common` names generated code), and
  the first proof files of each crate import the crate's module:
  `LdbBytes/Leb128Spec.lean`, `LdbBytes/Read.lean`, `LdbElf/Elf.lean`,
  `LdbInflate/Lib.lean`, `LdbInflate/Adler.lean`, `LdbLine/Util.lean`,
  `LdbDwarf/Lib.lean`, `LdbX86/Util.lean`, `LdbCfi/Util.lean`,
  `LdbExpr/Util.lean`. No statement changed; the 83 proof files and their
  axiom checks are those of before, and the build prints the same 17
  warnings.

Modules on 2026-12-05 (75,700 lines with the headers and the written-out
discriminants, against 74,558 merged): `LdbFmt` 15,716 lines (imports
`LdbBytes`, `LdbDwarf`), `LdbSymbols` 10,407 (`LdbBytes`, `LdbDwarf`,
`LdbElf`, `LdbLine`), `LdbDwarf` 9,662, `LdbExpr` 9,163, `LdbScope` 7,162
(`LdbBytes`, `LdbDwarf`, `LdbLine`, `LdbSymbols`), `LdbCfi` 5,566, `LdbX86`
4,248, `LdbLine` 4,027, `LdbElf` 3,817, `LdbUnwind` 2,895 (`LdbBytes`,
`LdbCfi`, `LdbExpr`, `LdbX86`), `LdbInflate` 2,273, `LdbBytes` 730, `Std` 34;
the ones not listed import `LdbBytes` only (`LdbBytes` and `Std` nothing).
The declarations are those of the experiment's modules, byte for byte, except
the source positions in `ldb-symbols`'s doc comments (`scan.rs` changed since).

Adding a crate, tried while another agent was making `ldb-fmt` use the new
`ldb-cxx` (with a scratch copy of `core/GATED` and of `proofs/Generated`):
`ldb-cxx` gated after `ldb-scope` gave a new `LdbCxx.lean` (7,486 lines,
imports `LdbBytes`, `LdbDwarf`) and a changed `LdbFmt.lean` (now also
importing `LdbCxx`); the other eleven crate modules and `Std` were
byte-identical. `lake build` on top of the existing build rebuilt
`Generated.LdbCxx` (4.3 s) and `Generated.LdbFmt` (9.5 s) and nothing else,
16 s in all. Aeneas on the thirteen crates (85,846 lines after the split) took
51.7 s on 8 CPUs. While `ldb-cxx` is not gated, the merged run makes its items
foreign and the translation declares axioms for them
(`axiom ldb_cxx.consts.KIND_NONE : Result Std.U8`, ...), which fails the gate:
a gated crate may only depend on gated crates.

Measured on the development host with the twelve crates, 13:45-14:05; load is
the 1-minute average before the run (most of it the decay of the previous
measurement; other agents began building new crates towards the end). A crate change was simulated by adding a definition to its
module and running `lake build` (a Rust change rewrites only that crate's
module, see above; Charon, Aeneas and the split cost the same whichever crate
changed). Memory sampled every 0.5 s.

| | Before (one module, Aeneas on 32 CPUs) | After | Load |
| --- | --- | --- | --- |
| Aeneas | 116-139 s, 6.2 GB | 37.1-38.7 s (5 runs), 5.2 GB | 0.1-7 |
| Translation stage (Charon, Aeneas, split) | 106-123 s | 45.9-46.7 s (71.7 s for the gate that waited for the lock) | 0.1-7 |
| `check.sh --update --no-cache`, empty `proofs/.lake/build` | 328 s: `cargo test` 78 s, translation 106 s, `lake build` 143 s | 244.8 s: `cargo test` 97.9 s, translation 46.7 s, `lake build` 100.0 s | 0.1 |
| Cold `lake build` alone (Mathlib prebuilt) | 143-168 s (`Generated.LdbCore` 50-61 s, then 83 modules, 427-470 s summed) | 91.4 s; 96 modules, 490 s summed, of which the 13 generated 78 s (`LdbExpr` 29 s, `LdbFmt` 10 s, `LdbDwarf` 8.2 s, `LdbSymbols` 6.1 s, the others under 6 s) | 3.5 |
| Rebuild after a change to `ldb-fmt` (top) | `Generated.LdbCore` and every proof: 143-168 s | 9.2 s: `Generated.LdbFmt` only (8.1 s); restoring it, 9.2 s | 5.8 |
| Rebuild after a change to `ldb-bytes` (bottom) | the same 143-168 s | 90.5 s: the 12 crate modules (79 s summed) and the 76 proof modules outside `Proofs.Common`; restoring it, 90.2 s | 4.5 |
| Largest Lean process | 3.7-3.8 GB (`Generated.LdbCore`) | generated: 1.88 GB (`LdbFmt`; the others 1.1-1.7 GB); overall 3.28 GB (`Proofs.LdbExpr.Derived`, which imports Mathlib through Aeneas) | |
| Memory in use on the machine, cold `lake build` | not measured | 1.5 GB before, 7.7 GB peak, at most 15 Lean processes | 3.5 |
| `check.sh` with a cache hit | 1.5-2 min: `cargo test` 78-107 s, translation 8-9 s (Charon), `lake build` 2-6 s | 105.1 s: `cargo test` 95.9 s, splitter tests 0.0 s, translation 7.8 s (Charon), `lake build` 1.2 s | 5.3 |

Not every Rust change to a lower crate is as cheap as its Lean change. Lean
keeps doc comments in the `.olean`, and Aeneas's carry the source lines, so an
edit to `ldb-bytes` that only shifts lines changes `Generated.LdbBytes`. The
generated modules use the module system (`module`, `public import`) and were
not rebuilt for it, but the proof files are not modules and were: changing
one `Source:` line in `LdbBytes.lean` rebuilt `Generated.LdbBytes` (1.1 s)
and all 76 proof modules above it, 88.0 s (load 6.9). Two ways to avoid it,
neither done: the splitter could drop the `Source:` lines, or the proof
files could become modules.

## Rejected constructs and the rewrites that worked

| Construct | Message | Rewrite |
| --- | --- | --- |
| A loop inside a method taking `&self`, where `Self` holds a borrow (`Elf<'a>` has `data: &'a [u8]`). Same for any `&T` with `T` holding a borrow, live across a loop | `Joining region abstractions containing shared loans whose shared value contains borrows is not supported yet` | Make such structs `Copy` and take them by value (`fn section(self, i)`). Loops over a plain `&[u8]` parameter are fine. |
| A `?` before a loop, combined with a loop whose body has both a `?` and a `return` (e.g. `let t = f()?; while .. { let x = g()?; if .. { return Ok(Some(i)); } }`) | `Early returns inside of loops are not supported yet` | Move the loop into its own function whose body starts with the loop, and pass the unwrapped values in (`section_index_by_name` → `find_section_named`). Observed separately: a leading `?` with a loop that has only a `return` works, and so does a loop with `?` and `return` and no leading `?`. |
| Two loops in one function, each with an early `return` | `Breaks to outer loops are not supported yet` in a test crate; `Returns inside of nested loops are not supported yet` in `ldb-elf` (that version also took `&self`) | One loop per function (`build_id_in_sections`, `build_id_in_segments`). |
| A loop matching a call result that is a tuple holding a borrow and returning the borrow: `match note_at(d, off) { Ok(Some((n, next))) => { .. return Some(n.desc) .. } }` | `Internal error, please file an issue` | Let the loop handle only values without borrows (`NoteHeader`, offsets and sizes), return one of those, and take the sub-slice after the loop (`build_id_note` + `build_id_in`). |
| A loop that builds and returns a struct holding borrows, after several fallible calls on `self` and on that struct (the first version of `Elf::dynamic`) | `Internal error, please file an issue. Found an already registered mapping: abs@78 -> borrow@2` | Have a loop that returns only an index (`program_header_index_by_type`), then build the borrowed result in straight-line code. A simpler loop that returns a struct with a borrow did translate in a test crate, so this is not a blanket rule. |

Shapes that did translate: `while` loops with a single `return` or `break`;
`?` inside loops; returning a borrowed sub-slice from inside a loop
(`cstr_at`); `Option<&[u8]>` from a helper returned from inside a loop;
`if let` inside a loop on values with no borrows; `for i in 0..n` (Aeneas warns
that its `Step` model lacks `forward_overflowing` and `backward_overflowing`,
but the translation succeeds); methods on `Copy` structs that take `self` by
value; `impl From<read::Error> for Error` used by `?`.

## Standard-library items

Came out as `axiom` (no model in the Aeneas Lean library). Avoid these in core
code, or keep them out of the translation:

| Item | Where it came from | What we did |
| --- | --- | --- |
| `core::result::Result::is_err` | `x.is_err()` | `!x.is_ok()`; `is_ok` is modeled |
| `core::result::Result::ok` | `x.ok()` | explicit `match` |
| `PartialEq` for `Result` (`core.result.Result.Insts.CoreCmpPartialEqResult.eq`) | `f(x) == Ok(0)` | `match` |
| `PartialEq<[u8; N]>` for `[u8]` (`Slice.Insts.CoreCmpPartialEqArray.eq`) | `name == b"GNU"` | compare bytes one by one (`is_gnu`), or compare two slices |
| `Option::copied` | `d.get(i).copied()` | not used |
| `TryFrom<u64> for usize` | `usize::try_from(v)` | `if v > usize::MAX as u64 { .. } else { v as usize }` (`read::usize_from_u64`) |
| `core::fmt::Formatter::debug_c_like_enum_write_str`, `Debug for [T]` (`Slice.Insts.CoreFmtDebug.fmt`) | `#[derive(Debug)]` on an enum with many variants, and on structs with slice fields | `--exclude '{impl core::fmt::Debug for _}'` (in `check.sh`) drops all `Debug` impls from the translation. A two-variant enum's derived `Debug` (in `ldb-bytes`) uses `Formatter::write_str`, which is modeled, but it is excluded too since the option applies to the whole merged translation. |

Seen to be modeled (they become Aeneas library calls, not axioms):
`<[T]>::len`, `buf[i]`, `&buf[a..b]`, `&buf[a..]`, `&buf[..b]`, slice `==`
slice, `usize`/`u64` `checked_add` and `checked_mul`, `u64::wrapping_sub`,
`as` casts between integer types, `<<`, `|`, `&`, `%`, `/`, `Option::is_some`,
`Option::unwrap_or`, `Result::is_ok`, `?` on `Result` (`Try::branch` and
`FromResidual`, verbose but complete), `From` used by `?`,
`u32::from_le_bytes`, `<[u8; 4]>::try_from(&[u8])`, `<[T]>::get`,
`<[T]>::split_at`, `usize::MAX`, `Vec::push`.

In the final output, no module of `proofs/Generated` contains an `axiom`; `check.sh` fails if a translation declares one.

## Spurious warning

Aeneas always prints `The crate contains extracted external, unknown
definitions` for the core crates, even when the output has no axioms. The LLBC
contains `opaque type ()` (the unit type), which is the likely trigger.
`aeneas -print-unknown-externals`, meant to list the culprits, crashes on it
with `Failure("Can't convert the name of a tuple to a pattern")`.

## Style that kept `ldb-elf` translatable

- Plain `while` loops with an index; no iterators, closures or trait objects.
- At most one loop per function, at the top of its body when it can return
  early.
- Loops carry and return values without borrows (indices, offsets, headers
  as plain structs). Take sub-slices after the loop.
- Structs that hold `&'a [u8]` are `Copy` and passed by value.
- Check bounds once with `read::range_end`, then index with constant
  offsets from the checked base, so each `off + k` provably cannot overflow.

## `ldb-inflate`

Observed on 2026-12-02 at the pinned commits, translating `-p ldb-bytes -p
ldb-elf -p ldb-inflate` merged: no Aeneas errors, no `axiom`, the Lean file
(6,687 lines) checks with the `LEAN_PATH` recipe above. The whole crate
translated on the first attempt, so nothing here was rejected; the list is
of constructs now known to work.

- `&mut [u8]` and `&mut [u32]` parameters, read and written by index
  (`out[q] = b`, `table[i] = e`) inside a `while` loop, also when the loop
  calls other functions that take the same slice as `&mut`
  (`codes` -> `length_distance` -> `copy_match`). Aeneas turns each such
  function into one returning the updated slice next to its result
  (`Result ((Result (Usize × Usize) Error) × Slice U8)`), and the loop
  body takes and returns the slice as part of its state. Several `&mut`
  slices at once work too (`blocks(input, pos, out, lit, dist)`).
- A local array passed as `&mut [u32]` (`let mut lit = [0u32; 5632];
  blocks(.., &mut lit, ..)`): `Array.repeat` plus `Array.to_slice_mut`.
- `&mut [u8; N]` parameters (`repeat_len(lens: &mut [u8; 320], ..)`), and
  local arrays mutated in a loop and returned by value (`[u16; 288]`,
  `[u8; 320]`, `([u8; 19], usize)` in a `Result`).
- `&[u16; 16]` parameters and arrays passed by value (`offs: [u16; 16]`).
- `const` arrays (`const LEN_BASE: [u16; 29] = [..]`) become Lean `def`s of
  type `Array U16 29#usize`, indexed with `Array.index_usize`.
- A `const` whose value is an arithmetic expression (`1024 + 144 * 32`)
  becomes `def X : Result Usize` (the addition may fail), which every use
  must then unwrap. Writing the literal value avoids it.
- `loop { .. }` with several `return`s and `?`s in the body and no leading
  `?` (`codes`, `blocks`).
- `<[u8; 8]>::try_from(&[u8])` and `u64::from_le_bytes`; `a == !b` on `u16`;
  `x.checked_mul(8)`.
- `<<` on unsigned scalars is modeled as Rust does it: bits shifted out are
  dropped, and only a shift amount of at least the bit width fails
  (`UScalar.shiftLeft` in `Aeneas/Std/Scalar/Bitwise.lean`).
- Not tried, so avoided: `copy_from_slice`, `copy_within`, `swap_bytes`,
  `saturating_sub`, `is_multiple_of`, `Result::or_else`. Byte copies are
  plain loops.

No generic is instantiated with a mutable reference anywhere in the crate
(no `Option<&mut T>`, no `&mut` inside tuples or structs); that documented
limit was not tested.

## `ldb-line`

Observed while writing `ldb-line` (DWARF line programs, M1), translated
merged with `-p ldb-bytes -p ldb-elf -p ldb-line`. The final crate gives 0
Aeneas errors and 0 axioms, and the Lean typechecks with the `LEAN_PATH`
recipe above (about 9,070 lines in total, `lean` about 4 s).

| Construct | Message | Rewrite |
| --- | --- | --- |
| Two `impl From<X> for Error` where both source types are called `Error` (`From<read::Error>` and `From<leb128::Error>`) | Aeneas: `Name clash detected ... "ldb_line.Error.Insts.CoreConvertFromError"`, and aeneas exits non-zero. Trait impls are named after the last path segment of the type arguments. | Keep one `From` impl; map the other with a plain function (`leb_error`) and an explicit `match` instead of `?`. `#[aeneas::rename]` would also work but needs `register_tool`. |
| An early `return` before a loop whose body uses `?` (`if n > 8 { return Err(..) } while .. { read(..)?; }`) | `Early returns inside of loops are not supported yet` | Same remedy as the leading `?` case: put the loop in its own function (`uint_le` + `uint_le_bytes`). |
| `#[derive(PartialEq)]` on a struct with an `Option<T>` field (`Entry.md5: Option<usize>`, `Step.row: Option<Registers>`) | Translates, but the output holds `axiom core.option.Option.Insts.CoreCmpPartialEqOption.eq` | Write `PartialEq` by hand with a `match` on the options (`Entry`), or do not derive it (`Step`). |
| `let bad = v < 2 \|\| v > 5; if bad { .. }` | Aeneas succeeds, but Lean fails: `failed to synthesize Decidable bad`. The generated `let bad ← if v < 2 then ok true else ok (v > 5)` is elaborated with `bad : Prop`. | Write the condition inline: `if v < 2 \|\| v > 5 { .. }` typechecks. Only the boolean `\|\|`/`&&` bound to a variable showed this. |

Translated without trouble: enums with tuple variants carrying plain values
(`StrRef::Inline(usize, usize)`) stored in structs carried through loops;
`Option<Registers>` (a 12-field `Copy` struct) carried through a loop and
returned from inside it; methods on a `Copy` struct holding three slices,
taking `self` by value, with one loop each (Aeneas passes the struct to the
loop body as its flattened fields, 25 arguments, which is ugly but fine);
`u64::wrapping_add`, `u64::wrapping_mul`, `usize::checked_add`, `%` and `/` on
`u8`/`u64`, `as i8`/`as i64` casts, `Option::unwrap_or`, slicing
`&unit[..end]`, a long `if .. else if` chain on `u8` and `u64` constants,
and a `match` on a foreign crate's enum (`leb128::Error`).

Termination aids for the proofs: every loop whose step is not a plain
counter checks `if next <= off { return Err(Error::NoProgress) }`, so the
measure (`end - off`) decreases visibly in the loop body itself.

## Proof notes

What worked (and what did not) while proving L1 for `ldb_bytes::read` and
`ldb-elf` (`proofs/Proofs/LdbBytes/Read.lean`, `proofs/Proofs/LdbElf/*.lean`),
at the pinned Aeneas commit.

Layout. One Lean file per Rust module. Every function gets a `@[step]`
total-correctness triple `f args ⦃ r => … ⦄` with no precondition: that is the
L1 statement itself, and `step*` then uses it in every caller. The
postcondition matches on the returned `Result`; for the `read` primitives the
`Err` branch is exact (`Err` iff out of bounds) and the `Ok` branch gives the
bounds, the value (`le32`, `le64`) and, for `sub`/`sub_u64`/`tail`, that the
slice is a contiguous sub-list (`s.val <:+: buf.val`). Putting the infix fact
directly in those specs made the ELF memory-safety postconditions
(`section_data`, `dynamic_strings`, …) fall out of `step*` with no manual
steps. `Proofs/LdbElf/Total.lean` restates the main results plainly
(`∃ x, f args = ok x`). Generic lemmas live in `Proofs/Common.lean`.

Since 2026-12-02 the shared infrastructure of all crates is in `proofs/Proofs/Common/`
(`Basic`, `Arith`, `Spec`, `Tactics`, all imported by `Proofs.Common`); the per-crate
tactics named in the notes below (`dwarf_step`, `lstep`, `split_pairs`, `case_pair`,
`resolve_branches`, `finish_results`, `LoopPost`/`loop_spec`, `Total`) moved there, and
`dwarf_step`/`lstep` became the one tactic `step_auto`. `docs/proof-guide.md` is the
summary.

The default recipe for a function is `unfold f` then `step* by agrind`. The
`by agrind` matters: `step*` steps through `let r ← g; let cf ← branch r;
match cf with …` and splits on `cf`, but not on `r`, so facts from `g`'s
postcondition stay behind `match r with` and the overflow side conditions
(`off + 4 ≤ Usize.max`) are left open. `agrind` as the precondition tactic
case-splits those matches and closes them. When a later proof needs `r = .Ok v`
explicitly, `ok_of_branch cf_post ‹_›` (Common.lean) recovers it.

Pitfalls, each with its fix:

| Symptom | Cause | Fix |
| --- | --- | --- |
| goal `∀ e, residual = .Err e → ∃ v, (FromSame E).from e = ok v` after `?` | the library's `from_residual.spec` has a side condition `step*` does not discharge | precondition-free `@[step] from_residual_FromSame_spec` (Common.lean); one per crate-specific `From` impl too (`ldb_elf.from_residual_read_spec`) |
| `step*` fails with `Could not prove: Eq.mpr (… Nonempty ldb_bytes.read.Error …)` on `match r with \| .Ok x => … \| .Err _ => …` | `simp` reduces the unused binder `∃ (_ : Error), True` to `Nonempty Error` and cannot prove it | `instance : Nonempty Error` for every error enum (Read.lean, Elf.lean) |
| `step*` stops at `let x ← if c then ok a else ok b` | it does not step a bind whose left side is an `if` | after the first `step*`, `simp only [ite_bind, bind_ok, Std.bind_assoc]` then `step*` again. Aeneas `do` elaborates to `Std.bind`, not `Bind.bind`, so `ite_bind` (Common.lean) is stated with `Std.bind`; `simp` does not rewrite inside the arms of a `match` that has not been split yet, so it must run after `step*` reaches the `if` |
| constants such as `consts.SHDR_SIZE` block arithmetic | Aeneas makes them `@[irreducible]` | `@[simp, scalar_tac_simps, grind =, agrind =] theorem SHDR_SIZE_val : consts.SHDR_SIZE.val = 64` (Elf.lean) |
| `rename_i h` names the wrong hypothesis | `step*` leaves inaccessible marker hypotheses `_ : [> let x ← … <]` in the context | refer to the hypothesis by type, `‹r1 = _›` |
| `#print axioms` output fails the old `check.sh` grep | Lean wraps the result line for long names | replaced: the axiom check now runs in Lean (`#assert_standard_axioms`, `proofs/AxiomCheck/Tool.lean`) and fails the build itself; no output parsing, any name length |
| a postcondition `match r with …` proved by a lemma has a different matcher | a hypothesis depending on `r` was in scope, and Lean generalised it into the `match` | name the postcondition with a `def` (`IndexBelow`, `IdPost`) |
| byte assembly `b0 ||| (b1 <<< 8)` | `bv_tac`/`bv_decide` (suggested by the Aeneas docs) use `Lean.ofReduceBool`, a non-standard axiom | `or_shl_eq_add` (Common.lean), from `Nat.two_pow_add_eq_or_of_lt` |

Loops. A loop in a method on a `Copy` struct (`Elf`) is translated with the
struct's fields as separate parameters, and the body rebuilds the struct
(`Elf.section { data := s, … } i5`). Specs stated for an arbitrary `self`
apply to it directly. Each loop is a body spec (invariant `i ≤ n`, measure
`n - i`) plus `loop.spec_decr_nat`; the index searches share
`index_loop_spec` (Elf.lean) and the build-ID searches `id_loop_spec`
(Notes.lean). The note walk needed no invariant at all: the explicit
`if h.next <= off { return None }` makes `len - off` decrease in the body.

`Usize` is not fixed to 64 bits in the model (`Usize.max` is `U32.max` or
`U64.max`), so the proofs also hold on 32-bit hosts; `usize_from_u64`'s spec
needed `Usize.MAX_cast_U64_val` and `U64.cast_Usize_val_of_le` (Common.lean).

Axiom checks. One file per crate, `proofs/AxiomCheck/<Crate>.lean`, each
imported by the root module `proofs/AxiomCheck.lean` (since 2026-12-04 the
lake libraries have explicit roots instead of globs; `docs/proof-guide.md`
section 1). Each lists the crate's
main theorems with `#assert_standard_axioms` and sweeps every declaration of
its proof modules with `#assert_standard_axioms_in_modules Proofs.<Crate>`;
both are elaboration errors on any axiom besides `propext`,
`Classical.choice`, `Quot.sound` (including `sorryAx` and the per-use
axioms `native_decide`/`bv_decide` add, e.g.
`…._native.native_decide.ax_1_1`). The sweep is a check that nothing was
forgotten in the list; pointed at `Aeneas` itself it reports the library's
own `bv_decide` lemmas (`Aeneas.Std.U32.bv_mod_size`), none of which our
proofs use.

Build time (`lake env lean <file>`, imports prebuilt, this machine): Common
1.6 s, Read 5 s, Elf 6.3 s, Symbols 4 s, Notes 3.2 s, Dynamic 2.9 s, Derived 1.8 s,
Total 1.6 s; about 2.8 GB peak each.

## `ldb-dwarf`

Observed while writing `ldb-dwarf` (DWARF units, abbreviations, entries,
attribute forms, string/address/list tables; M1), translated merged with
`-p ldb-bytes -p ldb-elf -p ldb-dwarf`. Final state: 0 Aeneas errors, 0
`axiom`, about 14,000 Lean lines for the three crates, Aeneas about 25 s wall
on 32 cores, and `lean` on the file about 8 s with the `LEAN_PATH` recipe.

| Construct | Message | Rewrite |
| --- | --- | --- |
| Two `impl From<_> for Error` (`read::Error`, `leb128::Error`) | Same name clash as recorded for `ldb-line` above; aeneas exits 1 | Same rewrite: one `From`, plus `fn leb_error` and a `match` in `uleb`/`sleb`. |

That was the only rejection. Translated without trouble, all new relative to
the sections above:

- A `match` on a `u64` with about 50 `const` patterns, some joined with `|`
  (`DW_FORM_block | DW_FORM_exprloc => ..`), and a `_` arm (`form.rs`).
- `#[derive(PartialEq)]` on enums whose variants carry data: `AttrValue` (21
  variants, up to two fields), `LocListEntry` (variants with four fields),
  and on structs holding such an enum (`Attribute`). No axioms: only
  `Option` fields bring in the `PartialEq` axiom (see `ldb-line`). The
  crate's structs therefore use `has_dwo_id: bool` + `dwo_id: u64` instead
  of `Option<u64>`.
- Or-patterns that bind (`AttrValue::SecOffset(v) | AttrValue::Udata(v) =>`).
- Nested `if let` on a `?` result inside a method on a `Copy` struct
  (`Unit::sibling`).
- A `Copy` struct holding `&'a [u8]` and `&'a [usize]` (`Abbrevs`), nested in
  another `Copy` struct (`Unit`), passed by value into functions with loops.
- `&mut [usize]` written by index in a loop (`abbrev::fill_slots`), called
  after another function that clears the same slice (`index_table`).
- An empty slice literal `&[]` as a `&'a [usize]` struct field
  (`Abbrevs::unindexed`).
- A loop that calls a helper returning `Result<Option<(Attribute,
  AttrCursor)>, Error>` (plain-data tuple) and returns from inside on a
  match (`Unit::attr`).
- A loop carrying a whole plain struct and replacing it every turn
  (`b = apply_base_attr(b, a)` in `collect_bases`).
- Small private plain enums used only as a step result (`Step`, `LocStep`)
  matched in a loop body.
- `u64::checked_mul`, `u64::checked_add`, `u64::wrapping_add`.

Termination: every loop advances an offset that it checks against the
section length; where the advance comes from a decoded entry, the loop
checks `next <= off` explicitly (`lists::next_range`) or relies on the
entry being at least one byte (each documented at the loop).

Tooling note: Aeneas colours the level of each log line
(`[\e[91mError\e[39m]`) unconditionally, also when writing to a file (the
`-color` option only affects other trace output; `Logging.ml` always emits
the escape codes), so a plain `grep '\[Error\]'` never matches. `check.sh`
strips ANSI escapes (and turns the progress bars' `\r` into line breaks)
before searching the Aeneas log (`aeneas_errors`), and
the Charon log for rustc-style `error:` lines (`charon_errors`). At the
pinned commit every logged error also goes into `Errors.error_list`, which
makes Aeneas exit 1, so no zero-exit error could be produced from real
input; the grep is the second line of defence should that change.

## Proof notes: ldb-dwarf

L1 for every function of `ldb-dwarf` (`proofs/Proofs/LdbDwarf/*.lean`, one file per
Rust module plus `Derived.lean` and `Total.lean`; axiom check
`proofs/AxiomCheck/LdbDwarf.lean`). No Rust change was needed: every function
was total as written. What was new compared with `ldb-elf`:

| Symptom | Cause | Fix |
| --- | --- | --- |
| `step*` stops at `let (code, p) := val` | a `?` on a function returning a tuple leaves `val : A × B`, and `step*` does not destructure it | `split_pairs` (then `Lib.lean`, now Common): `cases` every local of a product type, then `step*` again. `dwarf_step` looped `split_pairs; step*` and `simp only [ite_bind, …]; step*` four times; now `step_auto` (Common) |
| final goal or overflow side condition fails although the facts are "there" | they sit behind `match r with …` in `rN_post`; `agrind` has to case-split every `r`, and with ten of them it gives up or times out | `resolve_branches` (Common): for each `h : cf = .Continue v`, use `ok_of_branch` to get `r = .Ok v`, `subst` it, and reduce the matches. Afterwards `scalar_tac` (or `agrind`) closes almost everything |
| side condition `i + os ≤ Usize.max` with `os = UScalar.cast .Usize offset_size` | `agrind` does not know the cast widenings (they are only `simp`/`scalar_tac` lemmas) | `attribute [grind =, agrind =] U8.cast_Usize_val_eq …`; plus `Usize.cast_U64_val` and `U64.cast_Usize_val_or` (no library lemma) |
| `step*` times out (`simp` in `transform`) on `direct_value_at` | a `match` on a `u64` with about 50 literal patterns | `split` first, then `step_auto` (formerly `dwarf_step`) in every case; `maxHeartbeats 4000000`; about 15 s |
| derived `PartialEq` of an enum with data (`AttrValue`, 21 variants) has `fail panic` arms | the translation compares discriminants, then matches both values; arms for different variants are unreachable only because the discriminants were equal | `cases self <;> cases other <;> simp [T.read_discriminant, lift, …]` (441 cases, under 5 s) |
| a loop or function ending in a tail call (`skip_children self val1` in `sibling`) | the result is the callee's `r` with its post behind `match r` | `cases r` before the solver |
| `IsCStrAt` (from `cstr_at`) does not give the length bound needed for `off + len + 1` | — | `IsCStrAt.lt : off + s.length < buf.length` |

Cursor progress is in the postconditions, so driver loops can be proved to
terminate: `die_at` gives `off < attrs_off ≤ data.len`; `next_attr` moves the
specification cursor by at least 2 bytes; `skip_children` returns a value
`≤ data.len`, `> off` when `off` is inside the unit, `= data.len` otherwise;
`sibling` is strictly past an entry read by `die_at`; `next_range` and
`next_location` return a cursor strictly past the input and inside the
section. The `value_at` postcondition is `off ≤ next ∧ (off < next → next ≤
len)`, because `DW_FORM_flag_present` and `DW_FORM_implicit_const` take no
bytes; termination of attribute walks therefore rests on the specification
cursor, not the value cursor. `Abbrevs::lookup` returns a declaration with
exactly the requested code for any slots, so a corrupt index is harmless.

Build time (`lake build`, this machine): Lib 2.5 s, Abbrev 4.6 s, Unit 14 s
(`header_at`), Form 19 s (`direct_value_at`), Tables 7 s, Lists 9 s, Die 19 s
(`sibling`, a 21-way match), Derived 4.6 s, Total 1.2 s.

## `ldb-x86`

Observed on 2026-12-02 while writing `ldb-x86` (x86-64 length decoder and
control-flow classifier), translated merged with every crate of `core/GATED`
plus `-p ldb-x86`. The crate translated on the first attempt: 0 Aeneas
errors, 0 `axiom`, and the Lean checks with the `LEAN_PATH` recipe above.
Nothing was rejected, so this is a list of constructs now known to work.

Cost of the tables. Five `const [u8; 256]` arrays (one per legacy opcode map
plus a memory-access table) become `def … : Array Std.U8 256#usize :=
Array.make 256#usize [ … ]` and are indexed with `Array.index_usize`.
Measured with `ldb-bytes` alone against `ldb-bytes` + `ldb-x86`: 716 vs
4,830 Lean lines, `lean` 1.7 s vs 4.4 s (1.5 vs 1.7 GB), so the whole crate,
tables included, adds about 3 s. A throwaway crate with three 256-entry
arrays (`u8`, `u8`, `u16`) and a `[u64; 4]` bitmap checked in 1.8 s
including the import, so 256-entry literal arrays are cheap; larger
encodings were not needed.

Constructs that translated:

- A 30-field `Copy` struct (`Insn`) built with a struct literal in one
  function, then copied into a local (`let mut x = insn;`), updated field by
  field (`x.len = …`), reassigned from a fallible call
  (`x = addressing(code, x, pos)?;`) and returned in a `Result`.
  `#[derive(PartialEq)]` on it (no `Option` fields) gives no axiom.
- The one loop of the crate (`scan_prefixes`) carries a plain 8-field
  struct whose fields it mutates (`p.rex = 0`) and returns from inside the
  loop with `return Ok(p)` / `return Err(..)`; Aeneas flattens the struct
  into the loop's parameters.
- `matches!(s, 0x0C | 0x0D | …)` with 24 alternatives on `u8`, and `match`
  on `u8` with range patterns (`0x70..=0x7F =>`) and or-patterns.
- `?` inside `match` arms (`1 => Ok(read::u8_at(code, pos)? as u64)`).
- Enums whose variants carry a struct (`Flow::JumpFar(MemOperand)`) or a
  nested enum carrying a struct (`Flow::CallIndirect(Operand::Mem(..))`),
  with derived `PartialEq`: no axiom.
- `Option<MemOperand>` as a return type (built with `Some`/`None`, never
  compared).
- `u64::wrapping_add`, `^` on `u8`, chained casts `x as u8 as i8 as i64`,
  `(d as u32 as i32) as i64`.
- Free functions taking a `Copy` struct by value from another module of the
  same crate (`crate::decode::mod_ignored(x)`), and reading a `const` array
  of another module by path (`crate::tables::ONE_BYTE_ACCESS[..]`).

Clippy suggests `(a..=b).contains(&x)` for `x >= a && x <= b`; the crate
keeps the comparisons (`#![allow(clippy::manual_range_contains)]`) since
`RangeInclusive::contains` was not tried with Aeneas.

Merged translation of the six crates on 2026-12-02: about 24,300 Lean lines,
Charon 4-6 s, Aeneas 56-77 s wall (the machine was shared with other jobs),
`lean` 16-23 s.

## Proof notes: ldb-inflate

L1 for every function of `ldb-inflate` (`proofs/Proofs/LdbInflate/*.lean`, one file per
module plus `Util.lean` and `Total.lean`), and `adler32` equal to a plain Lean Adler-32
(`adler.adlerSpec`). First crate with `&mut` slices and fixed-size table arrays; what worked:

- `&mut` results. Aeneas returns the updated slice next to the result, so a function taking
  `out: &mut [u8]` has type `Result (R × Slice U8)`. The spec uses a curried postcondition,
  `f … ⦃ (r : R) (t : Slice U8) => … ∧ t.length = out.length ⦄`, and `step*` destructures it
  (`r_post`, `r_post1`, … for the conjuncts). "Never writes outside the buffer" is that length
  equation plus the bounds `step*` checks at every `Slice.update`/`index_mut_usize` (the
  update itself is `Slice.set`, length by `Slice.set_length`). Several `&mut` arguments give
  `Result (R × Slice × Slice × Slice)` and a postcondition with one binder each (`block`).
- Loops over a `&mut` slice: the loop function carries the slice in its state tuple, so the
  invariant is `x.1.length = N` with `N` fixed outside. Write the body spec with `N` as a
  parameter and `hN : out.length = N`, then `loop.spec_decr_nat` as in `ldb-elf`. When the
  wrapper function is not `@[reducible]`, state a separate `@[step]` spec for the `…_loop`
  function itself (`fill_loop.spec`, `fill_codes_loop.spec`), otherwise `step*` stops at the
  `loop` inside the caller.
- Arrays. `Array.update` gives `a = arr.set i x`; reading back went through
  `Array.set_val_eq` and a list lemma `list_getElem!_set` (now in Common). `Array.index_usize`
  gives `x = arr.val[i]` (with a proof term), not `[i]!`: convert with `getElem!_pos`
  (`list_getElem_eq_getElem!`) before combining with invariants stated with `[j]!`.
  `Array.repeat n x` reads back with `array_repeat_getElem!`; give the index as `_` when the
  goal has `↑1#usize` rather than `1`.
- Constant tables (`LEN_BASE`, `CL_ORDER`, …): `theorem LEN_EXTRA_bound : ∀ x ∈ LEN_EXTRA.val,
  x.val ≤ 5 := by simp [LEN_EXTRA]` (each in well under a second), used as
  `LEN_EXTRA_bound i1 (by rw [i1_post]; exact List.getElem_mem _)`; give the element
  explicitly, `rw` cannot rewrite under the metavariable of `_`.
- `let (a, b) := val` after a `?` stops `step*` (it does not split the pair). Recipe, used
  about twenty times: `obtain ⟨a, b⟩ := val; have e := ok_of_branch cf_post ‹_›;
  simp only [e] at r_post; step*`.
- Shifts: `1#usize <<< l` needs `l < System.Platform.numBits`; having
  `numBits_ge_32 : 32 ≤ System.Platform.numBits` in the context before `step*` lets it
  discharge those itself. The value is `1 <<< l % Usize.size` (`one_shl_usize`). For `u32`
  values `Nat.and_lt_two_pow`, `Nat.or_lt_two_pow`, `Nat.shiftRight_eq_div_pow` did the bit
  bounds (`low_bits`, `reverse_bits`, the subtable index), with no `bv_decide`.
- `Usize.max ≥ 2^32 - 1` is not known to `scalar_tac`; `usize_max_ge` (Huffman.lean) adds it.
- `scalar_tac` timed out (200k heartbeats) in `fill_codes_loop.body` (14 loop variables,
  about 60 hypotheses after `step*`); `set_option maxHeartbeats 1000000 in` on that one
  theorem. The order of the goals `step*` leaves changes when a fact is added to the context
  (a goal it can now close disappears), so per-goal bullets broke twice; list the goals
  with `all_goals trace_state` again after such a change.
- `first | … | …` over goals: an alternative that leaves goals open does not fail; end each
  with `; done`.

Termination measures (all proven with `loop.spec_decr_nat`): `blocks` uses
`8 * input.length - p` (each pass reads the 3 header bits with `get`, which succeeds only if
they exist, and every block decoder returns a position `≥` its start; the specs carry
`pos ≤ p`, nothing else was needed); `codes` uses `out.length - q` (a literal needs
`q < out.length`, a match writes `LEN_BASE[li] + extra ≥ 3` bytes inside `out`);
`code_lens` `n - i` (runs of at least 3); `count_lengths`/`sort_symbols`/`fill_codes` and the
copy loops their counters; `fill` `end - i`, which needs `step > 0` (checked by `fill` before
its loop, so the loop body alone does not terminate for `step = 0`).

Rust changes made for the proofs (behaviour and tests unchanged, throughput 464 → 456 MB/s,
within run-to-run noise):

- `huffman::decode` (a bug on 32-bit hosts): `entry_value(e) as usize + sub` with
  `sub = low_bits(w >> root, entry_bits(e))` overflows a 32-bit `usize` for a table entry
  with a link width of 32 or more, which `decode` (public, any table) accepts. Now
  `checked_add`, `None => Err(InvalidSymbol)`. Unreachable with tables made by `build`.
- `huffman::fill_codes`: also rejects `l > maxlen`. Before, keeping the subtable index
  inside the subtable relied on `maxlen` being the longest length of `lens`, which holds
  from `kraft` but would need the counts' functional correctness to prove; with the check
  the private helper is total under just `root ≤ 10`, `maxlen ≤ 15`.

Not proven: the table-size claim (that `fill_codes`' "table full" error is unreachable for
complete codes). It is not needed for L1 (that branch returns `Err`, inside the bounds).
What it would take is listed in the `ldb-inflate` report; what is immediate is that no
subtable is ever created when `maxlen ≤ root`, which covers the code-length table (lengths
are 3-bit values, root 7) and both fixed tables (maxlen 9 and 5, roots 10 and 8).

Build time (`lake env lean <file>`, imports prebuilt): Lib 1.7 s, Util 2.5 s, Bits 4.5 s,
Adler 4.5 s, Huffman 16.7 s, Inflate 8.4 s, Zlib 2.8 s, Total 1.9 s, axiom check 2.0 s;
at most 3.0 GB each.

## ldb-cfi

Observed on 2026-12-02 while writing `ldb-cfi` (`.eh_frame`, `.debug_frame`,
`.eh_frame_hdr`, the call-frame instruction interpreter), translated merged
with every crate of `core/GATED` plus `-p ldb-cfi`. Final state: 0 Aeneas
errors, 0 `axiom`, 25,677 Lean lines for the six crates (about 4,860 from
`ldb-cfi`), Aeneas about 46 s wall on a loaded 32-core machine, and `lean` on
the file about 20 s with the `LEAN_PATH` recipe above.

| Construct | Message | Rewrite |
| --- | --- | --- |
| An `if` / `else if` chain of about 30 arms on a `u8` opcode, most arms with `?` (the first `Program::step`) | Aeneas succeeds, but Lean fails: `Type mismatch ... ok has type ?m → Result ?m but is expected to have type Result Unit`. Each `else if` nests one level deeper; at about 60 columns of indentation Aeneas's pretty-printer breaks `ok (x, ctx)` over two lines with the argument at the same column as `ok`, and Lean parses them as two terms. | A flat `match op { DW_CFA_NOP => .., DW_CFA_SET_LOC => .., A \| B \| C => .., _ => .. }` on `const` patterns; Lean gets one `match` with no nesting. Long chains elsewhere in the core (ldb-line `read_form`, about 15 arms) stay below the limit. |
| `let (a, b) = if c { (f()?, g()?) } else { .. };` and `if c { x = f()?; }` with mutable variables, followed by a long straight-line rest (the first `cie_at`) | Translates and typechecks, but `cie_at` alone became 342 KB of Lean: every `?` inside a branch that binds variables makes Aeneas copy the whole rest of the function into each branch and each error path. | Put each branchy read in its own small function returning a tuple (`cie_address_size`, `return_address_register`, `cie_augmentation`, `fde_augmentation`, `entry_length`, `entry_id`, `value_start`, `application_base`, `read_count`, `table_layout`); the caller is then straight-line `?`s. `cie_at` went to 22 KB. |

Translated without trouble, all new relative to the sections above:

- A `&mut` struct holding fixed-size arrays of enums with data
  (`UnwindContext`: a `RuleSet { cfa: CfaRule, regs: [RegRule; 128] }`, two
  more `RuleSet`s, and `[RuleSet; 8]`), passed to functions that index it
  (`ctx.current.regs[i] = rule`, `ctx.stack[ctx.depth] = ctx.current`,
  `ctx.current = ctx.stack[ctx.depth]`) and threaded through a `while` loop
  that also returns early (`Program::run`). Aeneas returns the updated struct
  next to the result, as for `&mut` slices.
- A `const` struct whose field is an array repeat expression
  (`EMPTY_RULES = RuleSet { regs: [RegRule::Unspecified; MAX_REGS], .. }`)
  and `[EMPTY_RULES; MAX_STACK]`: `Array.repeat`, no axiom.
- `#[derive(Clone, Copy)]` on a struct with an array field: the derived
  `Clone` is `*self`, no call into an array `Clone`. `UnwindContext` derives
  neither (a non-`Copy` derived `Clone` would call `Clone` for arrays, not
  tried).
- `#[derive(PartialEq)]` on enums with data (`RegRule`, `CfaRule`,
  `Pointer`) and on structs holding them, `impl Default`, `Option<u64>` fields
  in a `Copy` struct without `PartialEq` (`Bases`, `PointerContext`).
- `match` with a guard-free `Err(Error::NotCie) => .., Err(e) => ..` on a
  `Result`; a `match` whose arms are `{}` and `return Err(..)`.
- `u64::wrapping_mul`, `u64::wrapping_sub`, `checked_mul`, `checked_sub` on
  `usize`, `as` casts `u64 -> i64`, `u32 -> i32 -> i64 -> u64`,
  `u16 -> i16 -> i64 -> u64`, `Option::unwrap_or` on `checked_add`.
  Signed arithmetic was avoided on purpose: signed products are computed as
  `(a as u64).wrapping_mul(b as u64) as i64` (`i64::wrapping_*` untested).
- A binary search loop (`lo`, `hi`, `mid = lo + (hi - lo) / 2`) with a `?`
  call in the body.

Termination: every loop advances an offset bounded by a slice length and
checks `next <= off` explicitly where the step comes from a decoded
instruction or entry (`Program::run`, `find_fde_linear`); the augmentation
loop is a counter over the string; the binary search shrinks `hi - lo`.

## Proof notes: ldb-line

What worked while proving L1 for `ldb-line` (`proofs/Proofs/LdbLine/*.lean`,
axiom check `proofs/AxiomCheck/LdbLine.lean`), on top of the general proof
notes above.

Layout: `Util` (instances, `?` spec for `read::Error`, constants, the
tactics below, `LoopPost`/`loop_spec`), `Helpers`, `Tables` (DWARF 2-4 and 5
entry tables), `Header` (header parser, `LineProgram` accessors, strings),
`Program` (`program.rs` and `LineProgram::file`), `Derived`, `Total` (plain
statements and the main results). Build (`lake env lean`, imports prebuilt):
Util 2.0 s, Helpers 3.6 s, Tables 10.7 s, Header 6.7 s, Program 10.7 s,
Derived 1.8 s, Total 1.8 s; about 2.9 GB peak each.

Rust changes made for the proofs (behaviour unchanged, tests pass):

- `parse_header`: `pos += offset_size as usize` could overflow for an
  `offset_size` other than 4 or 8 (`offset_at` reads only 4 bytes then) on a
  unit near `usize::MAX` long; now `pos = add(pos, offset_size as usize)?`.
  Not reachable from `LineProgram::parse` (`unit_bounds` gives 4 or 8), but
  the private function was not total.
- `special(h, regs, opcode, p)` computed `opcode - h.opcode_base` unchecked,
  relying on its caller's `opcode >= opcode_base` test; it now takes
  `adjusted` and `step` subtracts after the test.
- `parse_header` was split into `header_start`, `header_fields` and
  `header_tables`. As one function its translation was about 1,000 lines:
  every `if` that only assigns mutable locals (`if version >= 5 { pos += 2 }`)
  duplicates the whole rest of the function in both branches, so code after
  three such `if`s appears eight times. `step*` then needed over 4M heartbeats
  and about 2 minutes, and still did not finish. Split, each piece takes a few
  seconds. Rule of thumb: in code to be proven, keep the work after an
  assigning `if` short, or move it into a function.

Tactics (written in `Util.lean`, now in `Proofs/Common/Tactics.lean`):

| Problem | Fix |
| --- | --- |
| `step*` stops at `let (a, b) := v` (Aeneas' translation of `let (x, q) = f(..)?;`): it does not split a `match` on a variable, and `split` fails on it inside the WP goal | `case_pair` (a small elab: `cases` on the first product-typed local that occurs in the goal), then `step*` again. When the pattern has a `_` (`let (v, _) := ..`), `dsimp only`/`simp only []` do not reduce the `match` on the new pair; full `simp` does, and `step* by agrind` also gets through it |
| `step* by agrind; tac` | parses as `step* by (agrind; tac)`; write `(step* by agrind); tac` (or a new line) |
| `repeat t` in a macro | applies `t` again only to the first resulting goal; use `repeat'` to continue on every subgoal |
| `agrind` fails (`False` goal, several `fun e => ..` equalities) on the end goals after a chain of `?`s | `finish_results`: `cases` every `core.result.Result` local (most cases contradict the `ControlFlow` facts), then `simp_all` and `scalar_tac` |
| a body spec in the shape `loop.spec_decr_nat` wants is rejected by `exact` with an identical-looking type | the `match` in the postcondition is a different matcher; state it through a `def` (`LoopPost post inv measure x`) and use `loop_spec`, a wrapper of `loop.spec_decr_nat` taking that form |
| defs in postconditions (`SkipPost`, `NotNoProgress`, ...) block `agrind` | unfold them in the goal before `step_auto` (`unfold f LoopPost NotNoProgress`) and in the hypotheses after (`simp only [..] at *`) |
| `i64` addition of `line_base as i64` and `(x % y) as i64` | `IScalar.val_mod_pow_greater_numBits` for `i8 -> i64`, and `Int.bmod_eq_of_le` for `u8 -> i64` (`UScalar.hcast_val_eq` gives a `bmod`) |
| derived `PartialEq` on an enum with data has `fail panic` arms for mismatched variants (after an equal-discriminant test) | `cases self <;> cases other <;> simp [lift, T.read_discriminant]` |

`lstep` (now `step_auto` in Common) = `step* by agrind`, then repeatedly (on every goal) `case_pair` or
`simp only [ite_bind, bind_ok, bind_assoc]` followed by `step*`.

`NoProgress`: the progress specs carry `Err e => e ≠ .NoProgress` (or a
weaker condition) from the leaves up, so the unreachability results needed
no separate pass: every helper whose error could flow into a loop says so.

## ldb-expr

Observed on 2026-12-02 while writing `ldb-expr` (DWARF expression decoder
and request/reply evaluator), translated merged with every crate in
`core/GATED` (`ldb-bytes ldb-elf ldb-inflate ldb-line ldb-dwarf`) plus `-p
ldb-expr`: 0 Aeneas errors, 0 `axiom`, 29,566 Lean lines in total, and the
file checks with the `LEAN_PATH` recipe above (27 s, 2.5 GB). Aeneas took
about 2 min 20 s wall here (the machine was shared with other agents).

| Construct | Message | Rewrite |
| --- | --- | --- |
| `a.ty != b.ty` on a derived-`PartialEq` struct (`Type`), in a translation that also contains a derived `PartialEq` comparing a `bool` inside an enum variant (here `ldb_dwarf::AttrValue::Flag(bool)`; earlier, inside ldb-expr itself, `Request::Call { die, section_relative: bool }`) | No error, but the output declares `axiom Bool.Insts.CoreCmpPartialEqBool.ne`. Each crate alone translated without it; only the merge showed it. `!=` brings in `PartialEq::ne`, and with `bool`'s `PartialEq` impl present Charon translates that impl's `ne` too, which Aeneas does not model (only `core.cmp.impls.PartialEqBool.eq` is). | Compare fields by hand (`same_type`). Avoid `!=` on non-primitive types in core code; `==` and derived `eq` are fine. Also avoid `bool != bool` (`an != bn`): write `if an { !bn } else { bn }`. |
| A helper function named `cont` (my `fn cont(st) -> Result<Outcome, Error>`) in a crate that has a loop | Aeneas succeeds, Lean fails: in the loop body `ok (cont (n, Reply.None, left1))` resolves `cont` to the crate function instead of `ControlFlow.cont` (`Application type mismatch`). | Do not name functions `cont` or `done` (renamed `proceed`). |
| `let lt = x < y; .. Op::Ge => !lt` | Aeneas succeeds, Lean fails: `failed to synthesize Decidable ¬lt` (the `let`-bound comparison is a `Prop`). Same family as the `\|\|` case under `ldb-line`. | Write every comparison inline in its `match` arm. |

Translated without trouble, all new relative to the sections above:

- A 1.7 KB `Copy` state struct passed and returned by value at every step,
  holding `[Value; 64]` (an array of a two-field struct whose field is
  itself a struct) and `[usize; 8]`, written by index (`s.stack[s.len] = v`,
  `s.calls[s.depth] = s.pc`) on a by-value `mut` copy. Lean: `Array Value
  64#usize` with `Array.update`. Initialised from a `const` struct value
  (`[GENERIC_PLACEHOLDER; STACK_SIZE]`).
- An enum carrying that struct by value in three variants (`Outcome::
  Continue(State)`, `Need(State, Request)`, `Piece(State, Piece)`) inside a
  `Result`, matched in a `while` loop with `?` and an early `return Ok(other)`
  (`run`).
- Public enums with named-field variants (`Request::Memory { addr, size }`,
  `Reply::BaseType { size, encoding }`) with derived `PartialEq`, and a
  private plain enum with up-to-five-field tuple variants stored in the
  state (`Pending::DerefType(u64, u8, u64, u64, bool)`), no `PartialEq`.
- A `match` on a 70-variant data enum (`Op`) split over four functions with
  `_ => next_function(..)` fall-through arms; or-patterns over many unit and
  tuple variants (`Op::And | Op::Or | ..`).
- `matches!` (with and without `!`), `i16 as u16 as usize`, `0i32 - (o as
  i32)` then `as u32 as usize`, `u8 as i8 as i64 as u64` sign extension,
  `x as i64` comparisons (`<`, `>=` on `I64`), `u64 << (n as u32)` and `>>`
  with a variable amount below 64, `!x` on `u64`, `wrapping_add`,
  `wrapping_sub`, `wrapping_mul`, `checked_add` on `u64`/`usize`,
  `checked_mul` on `u64`, `u64 / u64` and `%` after an explicit zero test.
- A loop function with a leading `?`-free bound check moved out
  (`le_bytes` calls `read::range_end` then `le_bytes_loop`).

No proofs were attempted. For L1, note that every stack index is guarded
by an explicit `if i >= st.len || st.len > STACK_SIZE` test, so no invariant
on `State` is needed to show the array accesses in range; `pc` is only used
through `read`/`op_at` (bounds-checked), and branch targets are checked
against `expr.len()` before being stored.

## ldb-unwind

Observed on 2026-12-02 while writing `ldb-unwind` (x86-64 unwinder as a
request/reply state machine over ldb-cfi, ldb-expr and ldb-x86), translated
merged with every crate of `core/GATED` plus `-p ldb-unwind`: 0 Aeneas
errors, 0 `axiom`, 0 `sorry`, 41,953 Lean lines in total (the `ldb_unwind`
items start at about line 35,000), and the file checks with the
`LEAN_PATH` recipe above (38-48 s). Aeneas took 107-162 s wall on the
shared machine (the eight gated crates alone: 73-80 s).

| Construct | Message | Rewrite |
| --- | --- | --- |
| `match s.rules[s.slot] { RegRule::Offset(o) => .., .. }`: a `match` directly on an array element (an array of a data enum, inside a by-value `Copy` struct) | Aeneas: `[Error] Not allowed to expand enumerations with several variants` at the scrutinee; the function's body is not translated (Aeneas exits 1 and writes a partial file with `sorry`) | Copy the element into a local first: `let rule = s.rules[s.slot]; match rule { .. }`. |

Note for log greps (`check.sh`'s `clean_log` does both since 2026-12-04):
Aeneas's progress bars are written with `\r`, so the
`[Error]` line can follow progress text on the same physical line; strip ANSI
codes *and* translate `\r` to `\n` before grepping for `^\[Error`.

Translated without trouble, all new relative to the sections above:

- An enum variant carrying another crate's 1.7 KB state struct and another
  crate's enum (`Phase::Expr(ldb_expr::State, ldb_expr::Reply)`,
  `Phase::ExprMemory(ldb_expr::State, u8)`), stored in a `Copy` struct that
  is passed and returned by value at every step, and matched with the
  payload bound (`Phase::Expr(e, r) => expr_step(secs, s, e, r)`). Driving
  ldb-expr's `step` from inside another crate's state machine needed no
  glue.
- A `Copy` struct of three borrowed slices (`Sections<'a>`) passed by value
  next to a caller-owned `&mut ldb_cfi::UnwindContext` (28 KB) into every
  step and into a fuel loop (`run`); a helper returning a sub-slice of one
  of its fields with an explicit lifetime (`fn expr_bytes<'a>(secs:
  Sections<'a>, ..) -> Result<&'a [u8], Error>`).
- Calling another crate's functions that take `&mut UnwindContext`
  (`FrameSection::unwind_row`), then passing `&UnwindContext` to a
  one-loop function that copies 17 rules into a local `[RegRule; 17]`
  and returns it.
- Public enums nesting another crate's data enums with derived `PartialEq`
  (`Request::Expr(ldb_expr::Request)`), and an enum with a `[u8; 16]`
  payload (`Reply::Code`, no `PartialEq` derived, to stay clear of array
  equality, which was not tried).
- `matches!` with or-patterns over a foreign data enum
  (`Flow::Call(_) | Flow::CallIndirect(_) | Flow::CallFar(_)`) and over
  variants carrying a large struct (`Phase::ExprMemory(_, _) | ..`);
  `if let Ok(x) = decode(code, off)` inside a `while` loop;
  `Option::unwrap_or` on `Option<u64>`; a `const` value of a struct from
  the same crate with only plain fields (`NO_INFO`); `u32` bit masks
  (`known >> r & 1`, `|= 1 << r`, `&= !(1 << r)`); `x.len() == 0`
  (`is_empty` was avoided, untried).
- Many small functions, each a `match` or an `if` that tail-calls the next
  (about 60 in `machine.rs`): no rest-of-function duplication, since no
  function does work after a branch.

The protocol keeps each `step` total and loop-free except for the CFI
search and row computation (loops in ldb-cfi) and one bounded loop over
the 16 code-window offsets (`x86_64::call_before`) and the 17 registers
(`callee_saved`, `extract`); `run` is the only fuel loop.

## Proof notes: ldb-x86

L1 for every function of `ldb-x86` (`proofs/Proofs/LdbX86/`: `Util`, `Decode`, `Window`,
`Flow`, `Derived`, `Total`; axiom check `proofs/AxiomCheck/LdbX86.lean`), plus the decoded
layout (`decode.Wf`: `1 ≤ len ≤ 15`, `offset + len ≤ bytes.len()`, opcode, ModRM, SIB,
displacement, immediate in that order inside the instruction), locality (`decode_window`:
the result depends only on `bytes[offset .. offset + 15]`) and the direct branch targets of
`flow` (`flow_direct_target`).

Rust changes (behaviour and tests unchanged; each guard is unreachable from `decode`):

- `two_byte`, `vex`, `xop`, `evex`, `rex2` computed `p.len + k` for a caller-supplied
  `Prefixes`, which overflows for `p.len` near `usize::MAX`; they relied on `after_prefixes`
  having read the byte at `p.len`. Each now starts with `if p.len >= MAX_LEN { return
  Err(TooLong) }`.
- `finish` computed `insn.opcode_pos + 1` and `disp_pos + insn.disp_size` for any `insn`
  (overflow for a large `opcode_pos` or `disp_size`). It now returns `TooLong` for
  `opcode_pos >= 15` and sets `disp_size = 0` before reading ModRM (every caller passes an
  `insn` from `start`, where both already hold).
- `le` returns `TooLong` for `pos + n > 15` (written `pos > MAX_LEN || n > MAX_LEN - pos`).
  Not needed for L1, but it makes `le` look at the first 15 bytes only whatever its
  arguments, which turns locality into plain rewriting (below).

What was new compared with the other crates:

| Symptom | Cause | Fix |
| --- | --- | --- |
| `step*` times out (`whnf`) on `modrm_ok`, `le`, `flow_one_byte`, `writes_rsp`, `mem_access` | a `match` on a `u8`/`usize` with many literal arms after some binds | `step_split` (now in `Common/Tactics.lean`): `repeat' (first \| close an ok leaf \| step \| split)`; or `step; …; split` by hand |
| `evex` timed out at 4M heartbeats; `vex` took 50 s | seven `let r = if c { 8 } else { 0 };` become `let r ← if c then ok 8 else ok 0`, and `step_auto`'s `ite_bind` splits the proof at each (2^7 paths times the map cases) | rewrite with `ite_ok` (`(if c then ok a else ok b) = ok (if c then a else b)`) and `bind_ok` before stepping: the value stays an `if` term and nothing splits |
| `step* by agrind` spent 18 s of 30 s in `grind` on `vex` | large contexts of bit-vector facts from the field computations; the side conditions are only `p.len + 3 ≤ usize::MAX` | `step_fast` (now in `Common/Tactics.lean`): `step_auto` with `step*`'s own discharger; `agrind` only where a fact sits behind `match r` (`after_prefixes`) |
| a struct-update argument `{ x with ext_r := … }` to `finish` needs `has_modrm = false` | `simp_all` on the whole context is slow | `start`'s post carries `Started x` (a `def`); `{x with …}.has_modrm` is defeq to `x.has_modrm`, so `exact DecPost_of_finish ‹_› ‹Started _›` closes the tail call |
| `simp_all` timed out closing `finish`'s layout goal | about 80 hypotheses | `obtain` the addressing facts, `rcases` the disjunctions, `refine ⟨?_, …⟩` the eleven conjuncts of `Wf`, `scalar_tac` each |
| `rfl`/`cases` on `ok a = ok b` fails ("dependent elimination") | `Result` is a coinductive interaction tree | `simp at h` (injectivity) then `subst` |
| an `if … then … else` that `simp only [ite_ok]` merged into one `ok (if …)` | the post is applied to an `if` | `split_ifs <;> simp only [Post]` |

Locality (`Window.lean`). `Window c c' := c.take 15 = c'.take 15` (which bytes exist and their
values, among the first 15). Every function taking the bytes gets a `*_congr` lemma
`f c … = f c' …`, proved by `unfold f; simp only [<callees' congr lemmas>]`: `byte_at` and
`le` look only below 15 before touching the slice, `scan_prefixes` is bounded by 15, and the
one remaining length test (`if len > 15 … else if len > code.len() …` in `finish`) is
rewritten as a whole by `ite_len_congr`. No relational Hoare reasoning was needed; with the
`le` guard the whole proof is about 200 lines and builds in 2 s.

`relative_target`: unfold it with `next_address`/`short_branch`, `simp only [lift, bind_ok,
ite_ok]` turns the body into one `ok (expr)`, and the value follows from
`IScalar.hcast_val_eq`, `U64.wrapping_add_val_eq`, `Nat.and_two_pow_sub_one_eq_mod` and
`wrap_add` (`(A % M + (r % M).toNat) % M = ((A + r) % M).toNat`, by `zify` and `omega`).

Build (`lake build`, this machine, shared with other agents): Util 3 s, Decode 24 s (of which
the `@[step]` attribute on `finish.spec` takes about 14 s), Window 2 s, Flow 8 s,
Derived 4 s, Total 1 s, axiom check 1 s.

## ldb-symbols

Observed on 2026-12-02 while writing `ldb-symbols` (per-unit index records,
`.debug_aranges`, ELF symbol and line-sequence records, fixed-size record
codec, binary searches over encoded tables, name hashing), translated merged
with every crate of `core/GATED` (the eight of 2026-12-02) plus `-p
ldb-symbols`. Final state: 0 Aeneas errors, 0 `axiom`, 49,082 Lean lines
(about 10,000 from `ldb-symbols`; 3,357 lines mention `ldb_symbols`), and the
file checks with the `LEAN_PATH` recipe above (`lean` 49-123 s and 3.2 GB on
a machine shared with other agents; Aeneas 157-506 s wall, 5.6 GB peak,
for the same reason).

| Construct | Message | Rewrite |
| --- | --- | --- |
| `let has_lk = if lk.is_none() { false } else { true };` right after `let lh = component_hash(name_bytes(secs, lk)?);` (`name_bytes` returns a `&[u8]` borrowed from a `Copy` struct of slices passed by value) | Aeneas: `[Error] Could not match the contexts` at the `if`; the function body is not translated | Move the borrowing call into a helper that returns a plain value (`name_hash(secs, n) -> Result<u64>`), and the `if` into its own function (`is_some_name`). |
| `#[derive(PartialEq)]` on a 40-field struct (`Attrs`, raw attribute values plus `has_*` flags) | Aeneas succeeds; Lean fails with `Type mismatch ... AttrValue.eq has type ... but is expected to have type Result ?m`: the derived `eq` nests one `if` per field, and past about 60 columns the pretty-printer breaks `let b ← f\n x y` so that the arguments become separate terms (the same breakage as the long `else if` chain under `ldb-cfi`) | Do not derive `PartialEq` on wide structs (it was not needed). A 19-field struct (`Entity`) and a 14-field one (`UnitInfo`) with derived `PartialEq` checked fine. |
| A local variable named `rec` (`Out::Emit(rec) => return Ok(Some((rec, n)))` in a loop) | Aeneas succeeds; Lean: `ambiguous pattern, use fully qualified name, possible interpretations [@Std.Error.rec, @ControlFlow.rec]`, then `elabDoMatch: sorryAx is not a matcher` | Do not name variables `rec` (renamed `item`). Same family as functions named `cont`/`done`. |

Translated without trouble, all new relative to the sections above:

- A caller-owned `&mut [Frame]` stack (a `Copy` struct of plain fields)
  written by index (`stack[st.depth] = f`) from a function called inside a
  loop that also threads a 14-field plain state struct (`ScanState`,
  holding a `ListCursor` and an `Owner` struct) and returns from inside on a
  `match` of a three-variant private enum, one of whose variants carries the
  big `Record` enum (`Out::Emit(Record)`).
- A `&mut [Record]` batch buffer (`Record`: a 9-variant enum, each variant a
  struct of up to 19 fields including nested `NameRef` structs) written by
  index in a loop (`out[i] = item`).
- A `Copy` struct holding a `Unit<'a>` (itself holding `Abbrevs<'a>`), a
  `Sections<'a>` with eleven slices, `UnitBases` and a `u8`, passed by value
  everywhere; Aeneas passes it to loop bodies as about 30 flattened
  parameters and rebuilds it.
- `match` on `u64` with `const` patterns from another crate
  (`ldb_dwarf::consts::DW_AT_*`, `DW_TAG_*`) joined with `|`, and a `_ =>
  return f(r, at)` fall-through arm splitting one big match over two
  functions (`apply`, `apply_constant`).
- `match (a, b)` on a pair of enums with data (`(Record::CodeRange(x),
  Record::CodeRange(y)) => ..`, `_ => 2`).
- `match (dies, lists)` on a pair of `Option<u64>`, `checked_mul(..).unwrap_or(u64::MAX)`,
  `u32::checked_add(1).unwrap_or(u32::MAX)`.
- `const` byte arrays (`[u8; 21]` written as `[b'(', b'a', ...]`) passed as
  `&[u8]` (`component_hash(&ANON_NAMESPACE)`). `*b"..."` was not tried.
- A generic private helper `fn bad<T>(r: Result<T, read::Error>) ->
  Result<T, Error>` instantiated at `u8`, `u16`, `u32`, `u64`.
- Struct literals whose every field is a `?` call (`Entity { class: g8(b,
  2)?, ..., name: gname(b, 96)? }`, 19 fields): straight-line, no
  duplication.
- Writing a little-endian value with a loop `b[p] = (v >> (8 * i as u32))
  as u8` guarded by `off.checked_add(i)` and `p < b.len()`, so the writer is
  total without a `Result`.
- Boolean conditions with `&&`/`||` passed as a function argument were
  avoided (`ok_if(a && b)`): by the `ldb-line` note such a value is a `Prop`
  in Lean; every validity check is written `if !(a && b) { return Err(..) }`.
- `Option<Registers>` (from `ldb-line`) matched with `if let` inside a loop
  that also carries `Option<Registers>` (`row_in_seq`).

Termination: the scan loop (`next_loop`) carries an explicit fuel bound
(`(unit length + 4) * (range sections length + 2)` steps without a
record, computed with checked arithmetic and saturated), because its
progress measure is lexicographic (DIE offset, then range-list cursor); the
`.debug_aranges` walk has a `2 * len` turn bound for the same reason (a step
either moves the offset or leaves a set, after which a header read moves
it). Every other loop is a counter, a binary search (`hi - lo`), or a
backward scan (`j` decreasing, capped by the caller's `max_scan`), or a
`ldb-line` program walk with the `next <= off` check.

## Proof notes: ldb-cfi

L1 for every function of `ldb-cfi` (`proofs/Proofs/LdbCfi/*.lean`: `Util`, `Pointer`, `Entry`
(lib.rs), `Hdr`, `Rules` (the interpreter invariant), `Program` (`step` and its helpers), `Run`
(`run`, `UnwindContext`, `unwind_row`), `Derived`, `Total`; axiom check
`proofs/AxiomCheck/LdbCfi.lean`). What was new:

- Totality on values the public API cannot build. `UnwindContext` and `EhFrameHdr` have
  private fields, but the Lean functions take any value of the structure. Two functions
  relied on an invariant only `new`/`parse` establish: `restore_state` indexed
  `stack[depth - 1]` with any `depth` (out of bounds for `depth > 8`), and
  `EhFrameHdr::entry` computed `2 * value_size as u64` unchecked. Both now check (the
  depth test became `depth == 0 || depth > MAX_STACK`; the entry size is a `checked_mul`), so
  every function is total with no precondition. Rule: a function must not rely on a
  constructor's invariant of a struct with private fields for its own totality.
- `&mut UnwindContext` (about 28 KB: `[RegRule; 128]` rows and `[RuleSet; 8]`) needed no
  special treatment: `Array.update` gives `arr.set i x`, read back through
  `Array.set_val_eq`. The invariant (`CtxOk n`: depth `≤ 8`, every expression range of the
  current, initial and remembered rows inside `[0, n)`) is stated with list membership
  (`∀ r ∈ regs.val, …`, `∀ rs ∈ stack.val.take depth, …`) rather than indices; pushes and
  pops are `List.take_add_one`/`List.take_set_of_le`/`List.take_subset_take_left`, register
  writes `List.mem_or_eq_of_mem_set`. Only the rows below `depth` are constrained: `reset`
  does not clear the stack.
- Postconditions of `&mut` functions as `∀ n, CtxOk n ctx → CtxOk n ctx'` compose through the
  loop (`run`'s invariant is the same implication from the starting context), and give
  "depth stays in `[0, 8]`" for free: any depth-`≤ 8` context satisfies `CtxOk (2 * usize::MAX)`.
- `step*` on the whole of `Program::step` (a 30-arm `match` on a `u8` after three `if`s)
  ran out of 8M heartbeats after 9 minutes. Stepping the prefix by hand (`step; step;
  split` for each `?`) and then `split` on the literal `match` (instant) followed by
  `step_auto` in every arm takes 40 s in total. A manual `split` on the `ControlFlow` of a
  `?` leaves `cf_post` in a shape `resolve_branches` does not recognise; recover with
  `rcases r1 with v | e <;> simp only [] at cf1_post r1_post` and
  `ControlFlow.Continue.injEq`.
- Naming the value of a call in a postcondition: `spec_self_eq` (now in `Common/Basic.lean`) turns
  `m ⦃ p ⦄` into `m ⦃ r => m = ok r ∧ p r ⦄`. With it `entry_header` returns
  `HeaderAt self off h` (`:= entry_header self off = ok (.Ok h)`, a `def` so `simp` leaves it
  alone), and because `entry_header` is a function (`HeaderAt.unique`), "the CIE pointer of a
  returned FDE is never the FDE itself nor another FDE" is a two-line consequence of
  `fde_at`'s postcondition. Likewise `find_fde`'s soundness is stated with
  `fde_at eh off = ok (.Ok (f, c))` and `f.contains pc = ok true`.
- Draft proof files left in `proofs/Proofs/` broke everybody's `scripts/check.sh` (the
  `Proofs` library was a glob). Fixed on 2026-12-04: the libraries have explicit roots, and
  a file is built only once its crate's root file imports it (`docs/proof-guide.md`
  section 1).
- Tactic details: after `step_auto`, run `resolve_branches` and the closers under
  `all_goals (try …)`, since `simp only … at *` can close a goal and the next tactic then
  fails with "no goals"; `apply h.set_cfa` may close its side goal by unification, so follow
  it with `<;>`, not `;`.

Not proven (not needed for L1): that no function ever returns `Err NoProgress` (the `Err`
postconditions are `True`, so the `n <= off` / `h.end <= off` checks in `run` and
`find_fde_linear` are not shown dead, although `step`'s and `entry_header`'s postconditions
make them so); functional correctness of the row computation
(`ctx.location ≤ pc < ctx.end`).

Build time (`lake build`, imports prebuilt, machine shared with other agents): Util 1.6 s,
Pointer 5.7 s, Entry 14 s, Hdr 3.4 s, Rules 1.2 s, Program 74 s (`step` about 40 s), Run 5.2 s,
Derived 1.6 s, Total 1.3 s, axiom check 1.4 s.

## Proof notes: ldb-expr

L1 for every function of `ldb-expr`, the state invariant, `run`'s fuel accounting, and a
first L3 slice (`proofs/Proofs/LdbExpr/*.lean`; axiom check `proofs/AxiomCheck/LdbExpr.lean`).
Layout: `Util` (instances, `?` spec for `read::Error`, constants, `NoFuel`), `Lib`
(`lib.rs`), `Op` (`op.rs`, `OpIn`, `DecPost`), `Stack` (`Inv`, `stk`, `frame`, stack
primitives), `Arith` (integer helpers, accessors, constructors), `Eval` (operations,
`OPost`/`SPost`), `Step` (`step`, `run`, `Trace`, `RunPost`), `Derived`, `Total`,
`Semantics` (item 4).

No function was partial: every stack access is guarded in the Rust (`len >= STACK_SIZE`,
`i >= len || len > STACK_SIZE`, `depth >= CALL_DEPTH`, `depth > CALL_DEPTH`), so L1 holds for
any `State` value, expression and `Reply`, with no invariant. The invariant
`Inv s := s.len ≤ 64 ∧ s.depth ≤ 8` is stated anyway and proven established by
`State::location`/`value`/`with_value` and preserved by `step` and `run`.

Rust changes (behaviour and tests unchanged; private items only, public API untouched), made
because the proofs of the original shapes were too slow:

- `unary`, `binary`, `compare` took the whole `op: Op` (70 variants) and matched on it with
  a `_` arm; Aeneas expands `_` into every remaining constructor, so `binary` + `compare`
  were 600 lines of Lean and their L1 proofs took 4.5 minutes (`cases op` then `step_auto`
  per arm, 4M heartbeats). Now `exec` maps the operation to small private enums
  (`Un`, `Bin`, `Cmp`), `operands` pops and type-checks both operands, `arith` computes,
  `comparison` + `compare_signed`/`compare_unsigned` compare. All of `Eval.lean` now builds
  in about 20 s. Rule: never pass a big enum to a helper that only handles a few variants;
  map to a small enum at the dispatch site.
- `step`'s "a location operation must be followed by a piece" test became
  `may_follow_location(op) -> bool` (a 70-arm `match` with a `_` arm inlined in `step`), and
  `entry_value`'s `Ok((Op::Reg(r), next)) => .., _ => None` became `register_of(op)`.

What worked:

| Problem | Fix |
| --- | --- |
| `let (m, b) ← match st.mode with …` (from `matches!(st.mode, Mode::Value)`) stops `step*` | `cases hm : st.mode <;> simp only [hm] <;> step_auto` (also for `st.loc`, `st.pending`) |
| `simp_all` leaves `h : Error.StackUnderflow = e ⊢ e ≠ .OutOfFuel` open after `resolve_branches`/`case_result` | `subst_vars` before `simp_all` (in the local `ev_finish` macro) |
| A postcondition `n ≤ 64 → d ≤ 8 → OutInv o` with `n` the input's stack length: after a `pop` the callee's hypothesis is `n - 1 ≤ 64 → …`, which `simp_all` cannot instantiate | finish with `try (intros; agrind)` |
| `maxHeartbeats` counts per declaration: `cases op <;> step_auto` over 70 constructors times out even when each case is cheap | raise it on that theorem (`exec` 2M, `step` 4M; `step` takes about 40 s) |
| Item 4 needs exact results, but `step*` on a functional goal over a list-valued spec is unwieldy | "equation form" lemmas from the `@[step]` specs (`peek_ok`, `pop_ok`, `push_ok`, `poke_ok`, `operands_ok`: `∃ s, f … = ok (.Ok s) ∧ …`, via `exists_ok_of_spec`), then `simp only [exec, <equations>, branch_ok, from_residual_same, Std.bind_ok]; rfl` per case; `simp` (not `simp only`) is needed to reduce `let (s, a, b) := (s, a, b)` |
| `refine ⟨_, by simp …, ?_⟩` leaves `x = ?m` | end the `by` with `; rfl` on the same line (a newline inside the anonymous constructor is a parse error) |
| `(i != 0#u64) = true` and friends | `simpa using h` gives `↑i = 0` directly, not `i = 0#u64` |
| `UScalar.size .U64` vs `U64.size` vs `2^64` | `simp [UScalar.size, U64.size, U64.numBits]`; the `wrapping_*_val_eq` lemmas are under `core.num.U64.` |
| sign extension (`sext`) and `as i64` | `Nat.and_two_pow` + `Nat.testBit` for the sign bit, `Nat.two_pow_add_eq_or_of_lt` for `b ||| ~~~m`, `UScalar.hcast_val_eq` + `Int.bmod_def` for the cast (`bmod_sext`) |
| derived `PartialEq` of the 66-variant `Op` | `repeat' (first \| split_ifs \| split)` then `simp`/`step*` per goal; about 60 s for `Derived.lean`, most of it `Op` |

Item 4 (`Semantics.lean`): `spec a op l` on the stack as a list of naturals (top first), for
generic values of `W a` bits (`8·a`, or 64 from `a = 8` on); `exec_spec` shows `exec` matches
it for lit/const, dup, drop, over, pick, swap, rot, neg, not, plus_uconst, and, or, xor,
plus, minus, mul, shl, shr and the six comparisons (on signed values, `sgn`). Not covered:
`shra`, `abs`, `div`, `mod`, typed values.

Build time (`lake build`, imports prebuilt, machine shared): Util 1.6 s, Lib 2.8 s, Op 15 s,
Stack 4 s, Arith 5 s, Eval 20 s, Step 45 s, Derived 70 s, Total 2 s, Semantics 5 s, axiom
check 2 s.

## ldb-scope

Observed on 2026-12-04 while writing `ldb-scope` (variables in scope at a
pc, `file:line` breakpoint addresses, post-prologue addresses), translated
merged with every crate of `core/GATED` (the ten of that day, `ldb-unwind`
and `ldb-symbols` included) plus `-p ldb-scope`, by the commands under
"Commands" with `--dest-file` in a scratch directory. Every translation
gave 0 Aeneas errors, 0 `axiom`, 0 `sorry`, and the file checked with the
`LEAN_PATH` recipe; the crate never needed a rewrite for Aeneas. Final
numbers: about 58,900 Lean lines in total (about 2,300 mention
`ldb_scope`), Aeneas 106-187 s wall and 6.0 GB peak, `lean` 42-62 s and
3.5 GB, on the shared machine. The largest generated `ldb_scope`
definition is about 100 lines (the derived `PartialEq` of `Loc`).

Nothing was rejected, so this is a list of constructs now known to work,
and of precautions taken whose necessity was not tested.

Translated without trouble, all new relative to the sections above:

- A crate depending on `ldb-symbols` and embedding its 40-field `Copy`
  struct `attrs::Attrs` as a field of its own `Copy` struct (`Attrs {
  base: ldb_symbols::attrs::Attrs, .. }`), threaded through loops
  (`collect`, `resolve`), and calling `ldb_symbols::attrs::apply` on the
  field each turn. Calling another crate's functions that return its own
  `Error` through generic mappers `fn index<T>(r: Result<T,
  ldb_symbols::Error>) -> Result<T, Error>` and `fn line<T>(..)` (one
  `From` impl, for `ldb_dwarf::Error`).
- A caller-owned `&mut [PathEntry]` stack passed to helpers that take
  `&[PathEntry]` (implicit shared reborrow of a mutable slice), and a
  `&mut [u64]` output passed as `&[u64]` to a search helper (`seen`) by a
  function that then writes it by index; also inside a loop that calls a
  function with its own loop over the same slice (`refine` -> `candidate`
  -> `scope::next_item`).
- A `[u64; 32]` array field in a `Copy` struct (`FileSet`) written by
  index in a pure function (`n.idx[fs.count] = i`) and read in a loop.
- A 9-variant data enum (`Loc`) with a struct variant and a variant holding
  another crate's struct (`NameRef`), inside a 17-field struct (`Scope`)
  inside a two-variant enum (`Item`), all with derived `PartialEq`: no
  axiom, and the Lean of the derived `eq` checks.
- Small private result enums carrying large structs, matched in loop
  bodies with an early `return` (`Feed::Hit(Row)`, `PFeed::Done(Prologue)`,
  `Out::Emit(Item)`).
- Functions with explicit lifetimes returning a borrowed slice from a
  `Copy` struct of slices, including `Ok(&[])` in a `match` arm
  (`directory_of<'a>(p: LineProgram<'a>, ..) -> Result<&'a [u8], Error>`).
- An insertion sort split over two functions (the outer loop calls a
  function whose loop swaps `out[j - 1]` and `out[j]` of a `&mut [u64]`).
- `usize::checked_add(1).unwrap_or(usize::MAX)`,
  `u64::checked_add(n).unwrap_or(low)`, `match` arms with six `|`-joined
  `const` patterns from another crate (`DW_TAG_*`), `if let Some(row) =
  s.row` on `Option<Registers>` in three loops.

Precautions kept (not tested whether they were needed): boolean
combinations stored in variables or struct fields go through tiny
functions (`both`, `either`, `within(low, pc, high)`, `empty_at`) rather
than `let x = a && b` or `contains: low <= pc && pc < high`; ifs that
assign before more fallible code use no `?` in the arm (a `?` after a
branch goes in a helper: `with_fallback`); `saturating_*` and
`unwrap_or_default` are spelled out (`clippy::manual_saturating_arithmetic`
allowed).

Termination: every walk advances a DIE offset inside the unit (each step
strictly increases it within a phase), a list cursor (`next_range`,
`next_location` progress, checked `n.off <= cur.off`), a line-program
offset (`s.next <= off` checked), or a counter. The scope cursor's
`next_item` adds a fuel bound like `ldb_symbols::scan` (`(unit length + 4)
* (2 * path length + 4)` steps without a record, saturated), because the
offset restarts at each scope on the path and a fallback scope sends the
descent back to an earlier sibling.

## ldb-fmt

Observed on 2026-12-04 while writing `ldb-fmt` (type-aware value rendering
under a budget: a request/reply state machine over `ldb-dwarf`, a bignum
float printer, a type-name printer), translated merged with every crate of
`core/GATED` (the ten of that day) plus `-p ldb-fmt`, by the commands under
"Commands" with `--dest-file` in a scratch directory. Final state: 0 Aeneas
errors, 0 `axiom`, 0 `sorry`, and the file checks with the `LEAN_PATH`
recipe. Three kinds of Aeneas rejection and two Lean failures along the
way, all fixed in the Rust (table below).

| Construct | Message | Rewrite |
| --- | --- | --- |
| A byte-string literal whose bytes are all equal (`b"..."`, `b"&&"`, `b"\\\\"`) | Aeneas: `[Error] Found unexpected constant: [46u8; 3usize]`; the function's body is not translated (Aeneas exits non-zero). rustc gives such a literal as a repeated-array constant, which Aeneas does not take. Single-byte literals and literals with differing bytes (`b"0x"`, `b"...+"`) are fine. | Build the bytes (`push_dots`: three `push(t, b'.')`), or include a different byte. A scan of the source for uniform `b"..."` literals of length 2 or more is cheap insurance. |
| A function returning `&'static [u8]` that picks between byte-string literals of different lengths (`if c { b", ..." } else { b"..." }`, a `match` of `b"struct "`, `b"union "`, ...) | Aeneas: `[Error] There should be no bottoms in the value`; body not translated. Each arm unsizes a different `&[u8; N]`. | Return a `Tok` (or emit in each arm). Passing a literal directly as a `&[u8]` argument (`emit(st, out, b"{")`) is fine. |
| A struct field named `ok` (`Probed { ok: bool, .. }`) | Aeneas succeeds; Lean fails in the derived `Clone`: `Type mismatch self.ok has type Bool but is expected to have type Result Probed`. Inside the namespace `ldb_fmt.render.Probed.Insts...`, the generated `ok self` resolves `ok` to the field projection `Probed.ok`. | Rename the field (`found`). Same family as functions named `cont`/`done` and variables named `rec`: avoid `ok` (and, untested, `fail`, `div`) as field names. A local or parameter named `ok` is harmless: Aeneas renames it `ok1`. |
| `decode_ieee` with `let class = if e == emax { if z { A } else { B } } else if e == 0 && z { C } else { D };` and `let (mh, ml) = if .. { (fh, fl) } else { with_bit(..) };` in one function | Aeneas: `[Error] Internal error, please file an issue` raised from `PureMicroPassesGeneral.simplify_let_branching` | One small function per branchy value (`ieee_class`, `ieee_mantissa`, `ieee_exponent`), each returning its `if` directly. |
| `let integral = enc == A \|\| enc == B \|\| ..;` then `if ok && integral` (`ty::hinted_kind`) | Aeneas succeeds; Lean: `failed to synthesize Decidable integral` (the `ldb-line` pitfall again, now with a `match` bound to `ok` before it) | Tiny functions returning the boolean (`hint_fits`, `is_integral`), called in the `if`. The crate now has no `let` bound to `&&`, `\|\|` or a comparison. |

Translated without trouble, all new relative to the sections above:

- A 3.6 KB `Copy` state passed and returned by value at every step:
  `[Frame; 14]` (a 24-field plain struct), `[Namer; 2]` each holding a
  `[Mod; 8]`, a `[u8; 256]` memory window, a `[u64; 8]` path; updated as
  `s.frames[n] = f`, `s.names[lv] = nm`, `m.mods[m.n].kind = k` (a field of
  an element of an array field of a by-value copy).
- The caller's `&mut [u8]` output buffer threaded through every step
  function and through loops that write it (`put_nuls`, `flag_names`); a
  single private writer (`out::copy_at`) behind the budget checks.
- `Reply::Memory { data: [u8; 256], len: u32 }` (an enum variant with a
  256-byte array, no `PartialEq`), and `Outcome::{Continue(State),
  Need(State, Request), Done(Summary)}` as in `ldb-expr`.
- `Ctx<'a>`: a `Copy` struct of a `Unit<'a>` (with its `Abbrevs<'a>` and
  caller-owned index slots) and five more slices, passed by value into every
  step and into DIE-walking loops (`find_member`, `dims_loop`, `flag_scan`).
- `?` on an internal error inside straight-line step code, and a `match` on
  the step's `Result` with error patterns (`Err(Error::Full) => truncate(..)`,
  `Err(Error::BadDwarf) => recover(..)`): the failed step is undone by
  continuing from the state before it.
- Bignums as local `[u32; 528]` arrays (five at once, 10 KB of stack)
  passed as `&mut [u32]`/`&[u32]` to one-loop helpers (`mul_small`, `add`,
  `sub`, `cmp`, `shl`, `divmod_small`) with explicit lengths; the Burger and
  Dybvig digit loop calls them with four `&mut` slices and returns a plain
  struct with a `[u8; 40]`.
- `i32`/`i64` arithmetic on exponents (`0i64 - e as i64`,
  `e as i32 - bias - frac as i32`, comparisons), `u64`
  `checked_mul`/`checked_add`,
  `Option::unwrap_or`, `Option::is_some` (not `is_none`, untried), `&'static
  [u8]` byte-string arguments, functions returning `Option<(Loc, u64)>` and a
  private three-variant enum carrying a `Copy` struct with an array
  (`Fetched::Ready(Raw)`), matched with tail calls in every arm.

Measured at the pinned commits (machine shared with other agents): the
merged translation of the ten gated crates plus `ldb-fmt` is 67,479 Lean
lines (4,952 mention `ldb_fmt`), Charon about 5 s, Aeneas 157-207 s wall
and 6.3-6.5 GB peak, `lean` 51-73 s and 3.7 GB. `ldb-bytes` + `ldb-dwarf` +
`ldb-fmt` alone: 25,874 lines, Aeneas 45-51 s and 2.7 GB, `lean` 15-35 s
and 2.4 GB.

Termination: every loop is a counter bounded by a slice or a constant, a
DIE walk whose offset strictly increases (`next_sibling` fails with
`BadDwarf` unless `next > off`), a bignum loop over a length bounded by its
slice, or the digit loop (at most 40 digits). `step` has no loop of its own
except these; a whole rendering is bounded by the budget (every value writes
at least one byte), `MAX_HOPS` typedef hops per value, and the DIE walks.

For the L2 budget proof: `out::put` and `out::put_mark` are the only
functions that write the buffer (through the private `copy_at`); `put`
writes only if `pos + n <= limit - reserve`, `put_mark` only if `pos + n <=
limit`, both also check the slice length; every byte goes through
`sanitize` (newline or 0x20..0x7e), so the text is ASCII. `Out::new` fixes
`limit = min(budget, buffer length)` and `reserve = reserve_for(limit) <=
limit`; `render::truncate` writes the longest of three markers that fits
`mark_room`, which is at least `reserve` (at least 3 when `limit >= 3`).

## ldb-cxx

Observed on 2026-12-05 while writing `ldb-cxx` (recognisers and bounded
traversal views for libstdc++'s containers and wrappers) and the additive
`cxx` module of `ldb-fmt` that drives it, translated merged with every crate
of `core/GATED` (the twelve of that day) plus `-p ldb-cxx`, by the commands
under "Commands" with `--dest-file` in a scratch directory, Aeneas and
`lean` under the shared `flock` on 8 CPUs (`taskset -c 0-7`). Every
translation gave 0 Aeneas errors, 0 `axiom`, 0 `sorry`, and the file checked
with the `LEAN_PATH` recipe; nothing had to be rewritten after a failed
translation (the precautions below were taken up front).

Dependency direction. `ldb-fmt` depends on `ldb-cxx`, not the other way:
the shell matches `ldb_fmt::Request` and `Outcome` exhaustively, so a new
request kind would break it, and the views are driven inside `ldb-fmt`
through its existing memory window and `Request::Memory`. `ldb-cxx`
therefore reads DWARF through `ldb-dwarf` with a small DIE layer of its own
(`dies`, `find`), not `ldb-fmt::ty`. With `ldb-fmt` gated and `ldb-cxx`
not, Charon makes `ldb-cxx` foreign and the merged run gets `ldb_cxx.*`
axioms: the two crates must be gated together.

Translated without trouble, all new relative to the sections above:

- A plain-data view state (`View`, 40 fields with `[u64; 10]` and a
  nested `Lay` holding `[u64; 10]`, `[u8; 10]`, `[u64; 8]`) returned with
  its event as a tuple, `fn step(v: View, got: Got) -> (View, Event)`, and
  destructured inside the one loop of the caller (`let (w, e) =
  ldb_cxx::view::step(vw, got); match e { Event::Read { .. } => match
  fetch(..) { .. }, other => return Drive::Ev(w, other) }`).
- `Result<View, (u8, u64)>` (a tuple as the error type), matched with `Err((p,
  a)) => return bad(v, p, a)`.
- `[Slot; MAX_PATH]` in `ldb_fmt::render::State` (each `Slot` a `View` and
  four `Ref`s), written as `s.cx[k].view.esize = es` (a field of a field of
  an array element of a by-value copy) and `s.cx[k] = Slot { .. }`.
- A generic error mapper `fn cx<T>(r: Result<T, ldb_cxx::Error>) ->
  Result<T, Error>` in `ldb-fmt`, instead of a second `impl From<..::Error>
  for Error` (`ldb_dwarf::Error` already has one; same last path segment).
- A `match` on `u8` byte literals (`b'v' => kind_v(n)`), `u8::MAX`,
  `&[]` passed as a `&[u8]` argument, 26-arm `match`es on `const` patterns
  returning `out::Tok` built from byte-string arguments (`kind_tok`).
- A field search with an explicit stack (`[Level; 8]` in a `Copy`
  struct), one entry read per turn of one loop, the turn in its own
  function returning a two-variant enum (`Visit::Hit(Place)` /
  `Visit::Next(Search)`); a template-parameter walk that steps into one
  parameter pack and back out with the same one-loop shape.

Precautions kept (not tested whether they were needed): comparisons stored
into fields or struct literals go through tiny functions (`nonzero(x)`,
`refs_local(src)`); slice inequality through `fn same(a, b) -> bool { a ==
b }` and `!same(..)` (`!=` on slices would bring in `PartialEq::ne`);
every `if`/`match` arm that would bind a value with `?` was flattened (`let
x = f(d, a.tdie)?` relying on `f(d, 0)` being harmless, instead of `if
a.found { f(..)? } else { 0 }`); `Option` tuples were not matched as a
whole (`match (rel(a), rel(b)) { (Some, Some) => .. }` became sequential
`let .. = match .. { None => return .. }`).

Totality. Each private helper checks what it needs again instead of relying
on the summary's checks: `deque_child` re-checks `cur >= first` and uses
`checked_add`/`checked_mul` for the slot, `string_capacity` re-checks the
character size before dividing, `deque_buf(0)` is 1, increments of
counters that a proof must take as arbitrary use a saturating `inc`. The
fuzz test also steps views with every field random, as a proof takes them.

Termination: the DIE walks advance a sibling cursor (`next_sibling` fails
unless it moves forward) under `MAX_CHILDREN`, a field search reads at most
`FIND_FUEL` entries with at most `MAX_NEST` levels, typedef chains stop
after `MAX_HOPS`, the `_M_rest` walk of a variant after `MAX_ALTS`. A view
does a constant amount of work per `step`; a traversal visits at most
`MAX_VISITS` nodes (each visit counted before the node is used), a walk up
or down a red-black tree at most `MAX_WALK` (128) steps, and the index-based
kinds stop at the size checked in the summary. `ldb-fmt` runs at most 256
view steps per renderer step.

Measured at the pinned commits (machine shared with other agents): the
merged translation of the twelve gated crates plus `ldb-cxx` is 84,903 Lean
lines (2,380 mention `ldb_cxx`; 400 declarations from `ldb-cxx` and
`ldb_fmt::cxx`, 10,263 lines, the largest `ldb_fmt::cxx::kind_tok` at 216),
Charon 11.6 s, Aeneas 105 s wall (with the lock) and 5.9 GB peak on 8 CPUs,
`lean` on the merged file 53 s and 4.4 GB. `ldb-bytes` + `ldb-dwarf` +
`ldb-cxx` alone: 17,684 lines, Aeneas 1.8 GB, `lean` 9.7 s and 2.2 GB.

## ldb-disasm

Observed on 2026-12-05 while writing `ldb-disasm` (Intel-syntax text for
`ldb-x86`'s decoded instructions: table lookup, operand decoding, prefix
words, text into a caller-provided buffer), translated merged with every
crate of `core/GATED` (thirteen that day, `ldb-cxx` included) plus `-p
ldb-disasm`, by the commands under "Commands" with `--dest-file` in a
scratch directory, Aeneas under `taskset -c 0-7`. Every translation gave 0
Aeneas errors, 0 `axiom`, 0 `sorry`. One Lean failure (below); after the
fix the merged file checks with the `LEAN_PATH` recipe.

| Construct | Message | Rewrite |
| --- | --- | --- |
| A boolean expression passed directly as a function argument: `rep_word(b, u, i == l.f2 \|\| i == l.f3)` | Aeneas succeeds; Lean: `Application type mismatch: The argument b1 has type Prop but is expected to have type Bool in the application rep_word b u b1`. Aeneas binds the argument to a variable first, so this is the `let x = a \|\| b` pitfall of `ldb-line`/`ldb-expr` in argument position. | A tiny function returning the boolean (`last_of_its_value(i, l)`), called in the argument. Boolean tail expressions of `-> bool` functions (`a == x \|\| b == y`) and comparisons in struct literal fields (`zeroing: evex && p2 & 0x80 != 0`) were fine. |

Measured before choosing the table layout, on hand-written Lean files with
the header Aeneas writes (`maxRecDepth 2048`, `maxHeartbeats 1000000`), one
`def` each:

| Lean term | `lean` |
| --- | --- |
| `Array.make 256#usize [ .. ]` of `U16` (the `ldb-x86` tables) | 0.3 s per array above the 0.9 s import (16 arrays: 6.0 s) |
| `Array.make 512#usize [ .. ]` | fails: `could not synthesize default value for parameter 'hl'`, `maximum recursion depth` (the length proof is `by simp` over the list) |
| `match op with` 100 `#uscalar` arms returning a pair | 0.2 s |
| the same with 250 arms | 0.75 s |
| 500 arms | 2.3 s |
| 1000 arms | fails: `maximum recursion depth` |

So every table is cut into 256-entry literal arrays (`KEYS0`..`KEYS9`,
`VALS*`, `NAMES_A*`, `NAMES_B*`, `FORMS*`), each read through an accessor
whose `match` on `i >> 8` picks the chunk (`key_at`, `val_at`, ...). The
tables are generated (`gen/gen.py`) from hand-written `.tab` files, so the
chunking is mechanical. Mnemonics are not byte-string literals: picking one
of 1,579 literals would need a `match` far past the recursion limit, and a
function returning `&'static [u8]` literals of different lengths is the
`ldb-fmt` "no bottoms" error. Each mnemonic is packed into two `u64` (ten
6-bit characters each) in `NAMES_A*`/`NAMES_B*` and unpacked by a loop
(`text::put_name_part`). Byte-string literals are passed only as `&[u8]`
arguments to `out::put`; no literal has all its bytes equal (`ss` and `mm`
are written byte by byte; the `ldb-fmt` pitfall).

Translated without trouble, all new relative to the sections above:

- Entry values as `u64` bit fields (`(v >> shift) & mask` in small
  accessor functions), a binary search over the key chunks
  (`lookup::lower_bound`, `while lo < hi`) and a forward scan of the
  entries with the same key returning from inside the loop
  (`lookup::scan`), each in its own function.
- A `Copy` struct (`Decoded`) holding `[Operand; 4]` (a 15-field `Copy`
  struct), a `Words` struct with a `[u8; 16]` written by index, and an
  `Insn` from `ldb-x86`; built with a struct literal from four operand
  decodes `let (o0, u0) = operand(c, ...)` returning tuples.
- `match` on `u16` with `const` patterns from another module
  (`tables::LOC_E`, `SZ_*`; Aeneas inlines the values as `#uscalar`
  patterns), `match` on `u8` with 32 arms writing different literals
  (`text::put_cmp_pred`, 159 Lean lines).
- `i64` multiplication of a sign-extended `i8` by a factor below 65 (the
  EVEX compressed displacement), `u64::wrapping_add`/`wrapping_sub`,
  `(v as u32 as i32) as i64 as u64` chains.
- The caller's `&mut [u8]` threaded through every printing function, with
  one writer (`out::put_byte`) that writes only inside the buffer and
  returns `pos + 1` with `checked_add` (positions count the whole text, so
  a cut is visible).

Precautions kept (not tested whether they were needed): `x.encoding !=
Encoding::Evex` became `!is_evex(x)` (the `!=` rule); shifts by a value
from the input became `match`es (`operand::fraction_ms`) so no shift amount
can exceed the width; no `Option` anywhere in the crate; every `-> bool`
combination of comparisons is a function's tail expression.

Termination: every loop is a counter bounded by a slice length or a
constant (the writers, the name unpacking at 20 characters, the prefix scans
at 15 bytes, the operand and word loops at 4 and 16), the binary search by
`hi - lo`, and the entry scan by `NENTRIES`.

Measured at the pinned commits (machine shared with other agents): the
merged translation of the thirteen gated crates plus `ldb-disasm` is 93,484
Lean lines (3.85 MB); `ldb-disasm`'s 429 declarations are 8,581 lines, of
which the tables are 2,439 (2,471 entries, 1,582 mnemonics, 279 operand
forms in 36 arrays of 256). Charon 11 s; Aeneas 46-113 s wall (waiting on
the shared lock and CPUs), 205-239 s CPU, 5.9-6.0 GB peak on 8 CPUs; `lean`
on the merged file 63-126 s wall, 83-90 s CPU, 5.3 GB. `ldb-bytes` +
`ldb-x86` + `ldb-disasm` alone: 13,453 lines, Aeneas 3.9 s and 0.7 GB,
`lean` 16.4 s and 2.6 GB (against 4.4 s for `ldb-bytes` + `ldb-x86`).

## ldb-cexpr

Observed on 2026-12-05 while writing `ldb-cexpr` (C/C++ expressions for
`print` and probes: a shunting-yard parser into fixed postfix nodes, a
checker that types every node over DWARF through `ldb_fmt::ty`, a
DWARF-free evaluator, and display/error text), translated merged with every
crate of `core/GATED` (the thirteen of that day, `ldb-cxx` included) plus
`-p ldb-cexpr`, by the commands under "Commands" with `--dest-file` in a
scratch directory, Aeneas and `lean` under the shared `flock` on 8 CPUs.
Final state: 0 Aeneas errors, 0 `axiom`, 0 `sorry`, and the merged file
checks with the `LEAN_PATH` recipe. Three rejections along the way, all
fixed in the Rust:

| Construct | Message | Rewrite |
| --- | --- | --- |
| A tuple bound from an `if` or `match` in which one branch calls a function returning the tuple and another builds it: `let (rl, rh) = if op == N_NEG { fp::negate(lo, hi, fmt) } else { (lo, hi) };`, `let (b1, n1) = match kw { 1 => put_text(b0, 0, b"struct "), _ => (b0, 0) };`, `let (shi, slo) = if negative { shl128(0, 1, n) } else { (0, 0) };`, `let (x, _h) = match bits(e, s) { Ok(b) => b, Err(_) => (0, 0) };` | Aeneas: `[Error] Internal error, please file an issue` from `PureMicroPassesGeneral.simplify_let_branching`, four functions at once; Aeneas exits non-zero and writes no file. The `decode_ieee` row of `ldb-fmt` is the same failure: it needs no nesting, one tuple-valued `if` or `match` is enough. | A helper returning the branchy tuple as its tail expression (`float_unary`, `keyword_text`, `sign_bit`, `bits_or_zero`). Every `let (..) = if/match` of the crate was rewritten this way (also those Aeneas had accepted: `renormal`, `suffix_of`, `literal_format`). |
| `?` on an `Option` (`d = digit(d, v)?;` in a function returning `Option<Dec>`) | No Aeneas error, but the output declares `axiom core.option.Option.Insts.CoreOpsTry_traitTry.branch` and `..FromResidualOptionNever.from_residual`. `?` on `Result` is modelled, on `Option` not. | An explicit `match .. { Some(d2) => d = d2, None => return None }`. |
| A function named `done` (`compile::done`) | Aeneas succeeds; Lean: `Application type mismatch ... done (core.result.Result.Ok val, c1)` in loop bodies: the checklist's `cont`/`done` rule, met again. | Renamed `finish_compile`. |

Translated without trouble, all new relative to the sections above:

- State passed as `&mut` to every step function instead of by value and
  returned: `compile::step(ctx, c: &mut Compiler, reply)` (the
  `Compiler` holds the whole `Expr`: 64 nodes of about 150 bytes each,
  with two nested structs and three `ldb_fmt::ty::Ref`s per node, plus
  arrays of `TypeRef`), `eval::step(e: &Expr, st: &mut State, reply)`
  (`State` holds two `[Slot; 16]` arrays, each `Slot` with a
  `[u8; 64]`), and the fuel loops `run` calling them with the same
  `&mut` in every turn. Fields of array elements of the `&mut` struct are
  written in place (`c.expr.nodes[i].ty = t`, `st.stack[i].data = ..`).
- `&self` methods of a struct without borrows returning slices of an
  owned array field, also from two branches (`Expr::ident`,
  `Expr::type_name -> (u8, &[u8])`, `&[]` in one branch).
- A 60-variant fieldless `enum Kind` with derived `PartialEq` inside a
  plain `Error` struct; `match` on it split over five functions with `_ =>
  next(..)` arms (the last one is 673 Lean lines: Aeneas spells out every
  variant of a `_` arm).
- Public enums with array payloads nested in a data enum:
  `Reply::Var { ty: TypeRef, global: bool, loc: VarLoc }` with
  `VarLoc::Bytes { data: [u8; 64], len: u8 }`, `Reply::Memory { data:
  [u8; 16], len }`, matched with the payload bound.
- `match` on a pair or triple of `u8` with byte-literal patterns (register
  names `(b'r', b'a', b'x') => ..`, up to nine arms), and `match`es on
  `u64` keyword codes.
- Calling `ldb-fmt`'s public helpers across crates: the type model
  (`ty::locate`, `attrs_at`, `ref_of`, `far_ref`, `dims`,
  `member_offset`, `enum_value`), its bignums (`num::mul_small`,
  `mul_pow10`, `shl`, `divmod_small` on a local `[u32; 96]`), its float
  decoder and scalar printer (`float::decode`, `scalar::push_base`,
  `out::Tok`).
- `i64` exponent arithmetic and 128-bit mantissas as `(u64, u64)` pairs
  for correctly rounded float conversion; `u64::wrapping_mul` and signed
  division done on magnitudes.

Precautions kept (not tested whether they were needed): no `let` bound to
a comparison or `&&`/`||` anywhere (`ldb-disasm` has since confirmed the
argument-position case fails in Lean): comparisons passed as arguments
became `if c { 1 } else { 0 }` or tiny functions (`is_shl`, `nonzero`,
`in_mem`); no byte-string literal with all bytes equal (operators are
lexed byte by byte, messages avoid `==`, `&&`, `||`, `<<`, `>>`); every
loop function whose body has `?` starts with its loop (`first_child` calls
moved out: `walk_members` + `members_loop`); `saturating_*` spelled out.

Termination: the parser's loop reads one token per turn under a bound of
the text length (every handler moves `pos` forward), the look-ahead loops
likewise; DIE walks advance `next_sibling`; typedef, size and naming walks
stop after `MAX_HOPS`; a member search reads at most `MAX_SEARCH`
structures with a queue of `MAX_QUEUE`; a C++ reference to a reference (a
DWARF cycle) is an error rather than another dereference. The checker moves
to the next node after a bounded number of phases; the evaluator's jumps
only go forward. Both state machines also stop at `MAX_STEPS`.

Measured at the pinned commits (machine shared with other agents): the
merged translation of the thirteen gated crates plus `ldb-cexpr` is
107,267 Lean lines (4.3 MB); cut by `scripts/split_generated.py`,
`LdbCexpr.lean` is 22,581 lines and 996 declarations (the largest module;
it imports `LdbDwarf` and `LdbFmt`). Charon 13.6 s; Aeneas 51-54 s wall,
245 s CPU, 6.2 GB peak on 8 CPUs; `lean` on the merged file 62-66 s wall
(107 s with the wait for the lock), 84 s CPU, 5.2 GB.

### C++ containers in expressions (2026-12-05)

`v[i]`, `*p`, `p->m` on the standard-library objects ldb-cxx recognises:
`ldb-cexpr` now depends on `ldb-cxx` (both gated; `ldb-fmt` already did, so
the crate graph stays acyclic: `LdbCexpr` imports `LdbCxx`, `LdbDwarf`,
`LdbFmt`). The checker calls `ldb_cxx::recognize` through a `Dies` built
from its `ldb_fmt::Ctx` and keeps the `Lay` in `Expr::cxs`; the evaluator
drives an `ldb_cxx::view` and asks the new `view::element` / `view::target`
where the element or the held value is; `Shape` got the pointee type of a
smart pointer (`ptr_ty`). Translated merged with the fifteen crates of
`core/GATED` on the first try: 0 Aeneas errors, 0 `axiom`, 0 `sorry`, and
the merged file checks with the `LEAN_PATH` recipe; only `LdbCxx.lean` and
`LdbCexpr.lean` changed (`LdbFmt.lean` is byte-identical: it never builds a
`Shape` literal). The checklist was followed up front; new and translated
without trouble:

- A foreign crate's `Copy` state machine inside the evaluator's `&mut
  State` (`st.cx: ldb_cxx::View`, about 450 bytes with its `Lay`), stepped
  once per evaluator step with `let (w, ev) = cview::step(st.cx, got);
  st.cx = w; match ev { Event::Read { addr, size, direct } => .., .. }`;
  the reply to its read kept as plain fields (`cx_got: u8`, `cx_val: u64`)
  and turned back into `Got` by a `match` on the code.
- Data enums of another crate matched with their payloads bound
  (`Elem::At { addr, direct }`, `Elem::Range { len }`, `Target::Null`),
  and a new enum with struct-like variants in `ldb-cxx` (`Elem`, `Target`).
- `[Cx; MAX_CX]` (a `u8` and a `Lay`) in `Expr`, written as
  `c.expr.cxs[k] = Cx { kind, lay }` through the compiler's `&mut`; an
  `&self` method returning an array element by value (`Expr::cx_of`).
- Two more fields in the `Error` struct (`aux2: u64`, `what: u8`) and six
  more `Kind` variants (67 in all, still derived `PartialEq`).
- `match what as u8 { cxk::PR_ORDER => .., .. }` on another crate's
  `const`s (as `ldb-fmt` does).

Measured at the pinned commits (machine shared with other agents): the
merged translation is 119,464 Lean lines after the split; `LdbCexpr.lean`
24,519 lines and 1,068 declarations (22,581 and 996 before), `LdbCxx.lean`
7,821 and 325 (7,596 and 314). Charon 14 s; Aeneas 137 s wall including the
wait for the shared lock, 6.2 GB peak on 8 CPUs; `lean` on the merged file
82 s wall with the lock, 6.3 GB.

Termination of the new evaluator phase: a node on a container runs one view
step per evaluator step; the view reads at most `NF` fields and the
shared_ptr counts before its summary, then the element is placed at once
(`element`/`target`) or is the view's next child (a deque: one read of the
buffer pointer; `vector<bool>`: none), so a container node takes a bounded
number of steps; `MAX_STEPS` stays the safety net.

## ldb-probe

Observed on 2026-12-05 while writing `ldb-probe` (experiments: the text form's
parser, the per-hit request/reply engine, fixed-size aggregates and their
reports), translated merged with every crate of `core/GATED` (fifteen that
day) plus `-p ldb-probe`, by the commands under "Commands" with
`--dest-file` in a scratch directory, Aeneas under the shared `flock` on 8
CPUs. The first translation gave 0 Aeneas errors, 0 `axiom`, 0 `sorry`, and
the merged file checked with the `LEAN_PATH` recipe; nothing had to be
rewritten after a failed translation, because the checklist was followed up
front (the precautions below).

Translated without trouble, all new relative to the sections above:

- An engine passed as `&mut Engine` to every input function (`hit`, `cond`,
  `capture`, `path`, `when`, `end`), returning `Result<Ask, Error>` with a
  fieldful `Ask` enum; the engine is a `Copy` struct of 419,160 bytes
  (`[ProbeState; 8]`, each with `[Stats; 6]`, each with `[Slot; 32]` holding
  a 40-byte text, `[u64; 256]`, `[u32; 517]`, two `[Ext; 4]`), all built from
  `const` values with nested array repeats (`EMPTY_PROBE_STATE`).
- Writes three levels down through the `&mut`: `e.probes[p].stats[k]` passed
  as `&mut Stats` to a helper (`add`), `ps.first[ps.nfirst] = row`,
  `st.top[m] = Slot { .. }`, `c.slots[i].count = inc(..)`.
- `u64::wrapping_mul`, `wrapping_sub`, `checked_mul`, `checked_add`, shifts by
  a `u32` (`m >> (e - 1)`), `!bits`, `%` and `/` on `u64` and `usize`.
- A parser over `&[u8]` with byte-string keywords passed as `&[u8]`
  arguments (`kw(text, a, e, b"probe")`, compared with slice `==` in a
  one-line `same`), one loop per function (statement, comma and `or`
  scanners with quote and bracket state), and errors as a small `Copy`
  struct.

Precautions kept (not tested whether they were needed): no `let` bound to a
comparison, `&&` or `||` (a field assigned one goes through a tiny function:
`was_cut`); no `?` inside an `if` arm that binds a value (`depth_of`,
`probe_name`, `probe_loc` return the branchy value); no tuple-valued `let`
from an `if`/`match`; no `Option` field and no derived `PartialEq` on the
large structs (tests compare their `Debug` text); `saturating_*` and
`leading_zeros` spelled out (`inc`, `add_sat`, a loop in `msb`); no
byte-string literal with all bytes equal; captured values enter the tables
only when their hit is recorded (`add_cells`), so a hit dropped half-way
changes nothing.

Totality: every loop is a counter bounded by a constant (`TOP`, `KMV`,
`EXACT`, `EXT`, `ROWS`, `SLOTS`, `NB`, `MAX_PROBES`, `MAX_CAPS`,
`MAX_WHEN`) or by the text's length (the parser's scanners move forward one
byte per turn; `statements` restarts after the statement's end). Insertion
sorts run their inner loop in a separate function bounded by the index.
Counters saturate (`inc`), histogram counts are `u32` and saturate too.
Natural L2 properties for later: every table stays within its bound (the
fuzz test checks them on random drives: Space-Saving counts sum to the
values seen, the histogram to the numbers, `kmv` strictly ascending,
extremes sorted), recorded hits never exceed hits, and `quantile`'s range
contains the true quantile (checked against sorted data in the tests).

Measured at the pinned commits (machine shared with other agents): the merged
translation of the sixteen gated crates is 126,677 Lean lines; cut by
`scripts/split_generated.py`, `LdbProbe.lean` is 7,213 lines and imports no
other crate's module (the crate has no dependency). Charon 14 s for all
crates; Aeneas 57-68 s wall on 8 CPUs; the merged file with `ldb-probe`
checked by `lean` in 100 s and 6.4 GB; in the gate (`check.sh --update`,
2026-12-05) `lake build` took 39 s, `Generated.Std` being unchanged so only
the new module and the proofs' unchanged roots were checked.
