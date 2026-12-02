# Aeneas notes for core crates

What Charon and Aeneas, at the commits pinned in `tools/aeneas` (Charon
`c15e066e`), did with the Rust in the core crates. Everything below was
observed while writing a crate or in small test crates written to isolate a
failure. If something isn't recorded here, it hasn't been tested. For the
proof side see `docs/proof-guide.md`.

## Writing core Rust: checklist

Merged from the per-crate sections below (each rule names where it was
found). Following these, the eight crates translate together with no error
and no `axiom`.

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
  check (line `special`); pass the checked value or check again.

Names and impls

- At most one `impl From<X> for Error` per crate when the source types share
  a last path segment (`read::Error`, `leb128::Error`): Aeneas names impls by
  it and fails on the clash. Map the other with a function and a `match`.
- Do not name functions `cont` or `done` (clash with `ControlFlow.cont` in
  loop bodies; expr).
- Write comparisons and `||`/`&&` inline in the `if`/`match` arm; binding
  them to a `let` makes a `Prop` and Lean fails with `Decidable` (line,
  expr).
- Derive `PartialEq` only on types without `Option` fields (it brings in an
  axiom for `Option::eq`); write it by hand or use `has_x: bool` + `x`.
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
tools/aeneas/bin/aeneas -backend lean -dest <scratch>/lean <scratch>/ldb_core.llbc
```

This writes `<scratch>/lean/LdbCore.lean` (file name from the LLBC file name,
namespace `ldb_core` from `--merged-crate-name`). `check.sh` passes one `-p`
per package listed in `core/GATED` (one name per line), so a crate under
construction enters the translation only once it is added there.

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

Aeneas parallelises over functions, so on a machine with few cores its time
is closer to the CPU figure.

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

In the final output, `LdbCore.lean` contains no `axiom`; `check.sh` fails if a translation declares one.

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

Axiom checks. One file per crate, `proofs/AxiomCheck/<Crate>.lean` (a
default `lean_lib`, picked up by glob, so `lake build` runs them all and a new
file needs no change to `check.sh` or the lakefile). Each lists the crate's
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
strips ANSI escapes before searching the Aeneas log (`aeneas_errors`), and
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

Note for log greps: Aeneas's progress bars are written with `\r`, so the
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
| `step*` times out (`whnf`) on `modrm_ok`, `le`, `flow_one_byte`, `writes_rsp`, `mem_access` | a `match` on a `u8`/`usize` with many literal arms after some binds | `step_split` (`Util.lean`): `repeat' (first \| close an ok leaf \| step \| split)`; or `step; …; split` by hand |
| `evex` timed out at 4M heartbeats; `vex` took 50 s | seven `let r = if c { 8 } else { 0 };` become `let r ← if c then ok 8 else ok 0`, and `step_auto`'s `ite_bind` splits the proof at each (2^7 paths times the map cases) | rewrite with `ite_ok` (`(if c then ok a else ok b) = ok (if c then a else b)`) and `bind_ok` before stepping: the value stays an `if` term and nothing splits |
| `step* by agrind` spent 18 s of 30 s in `grind` on `vex` | large contexts of bit-vector facts from the field computations; the side conditions are only `p.len + 3 ≤ usize::MAX` | `step_fast` (`Util.lean`): `step_auto` with `step*`'s own discharger; `agrind` only where a fact sits behind `match r` (`after_prefixes`) |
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
- Naming the value of a call in a postcondition: `spec_self_eq` (`Util.lean`) turns
  `m ⦃ p ⦄` into `m ⦃ r => m = ok r ∧ p r ⦄`. With it `entry_header` returns
  `HeaderAt self off h` (`:= entry_header self off = ok (.Ok h)`, a `def` so `simp` leaves it
  alone), and because `entry_header` is a function (`HeaderAt.unique`), "the CIE pointer of a
  returned FDE is never the FDE itself nor another FDE" is a two-line consequence of
  `fde_at`'s postcondition. Likewise `find_fde`'s soundness is stated with
  `fde_at eh off = ok (.Ok (f, c))` and `f.contains pc = ok true`.
- Draft proof files left in `proofs/Proofs/` break everybody's `scripts/check.sh` (the
  `Proofs` library is a glob). Draft elsewhere and check with `lake env lean <file>`
  (imports must be built modules), then move the file in once it builds without `sorry`.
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
