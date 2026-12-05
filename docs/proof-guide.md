# Proof guide

How to prove a core crate at L1 (and beyond), distilled from the proofs of
`ldb-bytes`, `ldb-elf`, `ldb-inflate`, `ldb-line`, `ldb-dwarf`, `ldb-x86`,
`ldb-cfi` and `ldb-expr`. The
per-crate "Proof notes" sections of `docs/aeneas-notes.md` hold the details and
the history; this is the short version. Everything named here lives in
`proofs/Proofs/Common/` (imported as `Proofs.Common`) unless a path says
otherwise.

## 1. Workflow for a new crate

1. Add the crate to `core/GATED` (the core crates it depends on must be
   gated too: the items of an ungated dependency come out as axioms), run
   `scripts/check.sh --update`, and check
   that the merged translation has no Aeneas error, no `axiom` and no `sorry`
   (the gate fails otherwise). The gate cuts the translation into one module
   per crate (section "Generated modules" below), so the crate's Lean appears
   as a new file, `proofs/Generated/<Crate>.lean` (`ldb_foo_bar` gives
   `LdbFooBar.lean`, module `Generated.LdbFooBar`), and no other crate's file
   changes. Review it; the crate's items are under
   `ldb_core.<crate>.<module>`. Commit the new file and
   `proofs/Generated/LdbCore.cache` with it: the cache lets later gate runs
   skip Aeneas while the core is unchanged.
2. Create `proofs/Proofs/<Crate>/` with one Lean file per Rust module, plus:
   - `Lib.lean` or `Util.lean` first: `instance : Nonempty Error` for every
     error enum of the crate, the `?` spec for each crate-specific `From`
     impl (`from_residual_read_spec`, copy it from `LdbElf/Elf.lean`), and
     `@[simp, scalar_tac_simps, grind =, agrind =]` value lemmas for every
     `const` the code does arithmetic or matches with (Aeneas makes constants
     `@[irreducible]`). It imports `Generated.<Crate>`, `Proofs.LdbBytes.Read`
     (which imports `Proofs.Common`) and, if the crate reads LEB128,
     `Proofs.LdbBytes.Leb128` (`read_unsigned_spec'`/`read_signed_spec'` are
     `@[step]` there).
   - `Derived.lean`: specs of the derived `Clone`/`PartialEq` impls.
   - `Total.lean`: the plain L1 statements, one per public function,
     `theorem f_total … : Total (f …) := total_of_spec (f.spec …)`.
   - `proofs/Proofs/<Crate>.lean`, the crate's root: one `import` per file of
     the directory.
3. Create `proofs/AxiomCheck/<Crate>.lean`: `import AxiomCheck.Tool` and
   `import Proofs.<Crate>`, list the main theorems with
   `#assert_standard_axioms`, and end with
   `#assert_standard_axioms_in_modules Proofs.<Crate>`.
4. Work file by file: `cd proofs && lake build Proofs.<Crate>.<File>` (any
   module below `Proofs` can be built by name), or `lake env lean <file>` for
   one file whose imports are built.
5. When the crate's files build without `sorry`, list them: the crate root in
   `proofs/Proofs.lean` and the axiom check in `proofs/AxiomCheck.lean` (one
   `import` line each). Finish with `scripts/check.sh`.

Generated modules. `proofs/Generated/` holds one Lean module per gated crate
(`Generated.LdbBytes`, `Generated.LdbElf`, …) and `Generated.Std` (the
standard-library trait impls Aeneas emits for the crates). The gate translates
all crates in one merged Aeneas run and `scripts/split_generated.py` cuts the
output into these modules; never edit them. Each starts with `public import`
lines for the modules of the crates it uses (`Generated.LdbScope` imports
`LdbBytes`, `LdbDwarf`, `LdbLine`, `LdbSymbols`), so importing a crate's
module brings in everything its definitions mention. Its declarations are in
a fixed order that depends only on that crate's Lean, so a change to one crate
rewrites only that crate's file. The `Generated` library builds every file in
the directory (a glob): a new crate needs no entry anywhere.

Import the module of the crate a file is about, never more than the proofs
need: a crate's first proof files (`Lib.lean` or `Util.lean`, and any other
file that imports no file of its own crate, such as `LdbInflate/Adler.lean`)
import `Generated.<Crate>`; the crate's other files get it through them;
proofs about the crates below come from their proof files
(`Proofs.LdbBytes.Read`). `Proofs.Common` imports only the Aeneas library.
Then a change to a crate rebuilds its module, the modules of the crates above
it and the proofs about those crates, and nothing else: a change to `ldb-fmt`
rebuilds `Generated.LdbFmt` alone (9 s), a change to `ldb-bytes` every crate
module and every proof outside `Proofs.Common` (90 s). Aeneas's doc comments
carry source lines, so a Rust edit that only shifts lines in a crate also
rebuilds the proofs above it (not the generated modules above it). There is
no `Generated.LdbCore` any more (it imported all crates, so every core change
rebuilt every proof). A scratch file outside
`proofs/` imports the crate modules it needs and is checked with
`lake env lean <file>`.

Roots, not globs, for the proofs. `lake build` compiles only the proof
modules reachable from the two root modules `proofs/Proofs.lean` and `proofs/AxiomCheck.lean`. A file
that no root imports yet, such as a draft next to finished proofs, is never
built by anyone else's `lake build`, so a half-written proof cannot break
another agent's proof work. The gate is stricter: `scripts/check.sh` fails
(stage "proof roots", naming the file) while any `.lean` file under
`proofs/Proofs/` or `proofs/AxiomCheck/` is not reachable from the roots, or
is built but not swept by an axiom check, so that every proof file in the
repository is built and axiom-checked. List a new file in its crate's root
file as soon as it builds, delete abandoned drafts, and keep drafts outside
`proofs/` (checked with `lake env lean <file>`) while someone else needs the
gate to pass.

The L1 statement of a function is a `@[step]` total-correctness triple with no
precondition, `f args ⦃ r => post ⦄`. Once proven, `step*` uses it in every
caller, so callers never unfold callees. Put in the postcondition whatever the
callers need: bounds of returned offsets (`off < p ∧ p ≤ buf.length`), that a
returned slice is a contiguous sub-list (`s.val <:+: buf.val`), that a `&mut`
buffer keeps its length, which errors are impossible
(`Err e => e ≠ .NoProgress`). Facts proven at the leaves flow upwards for
free; adding them later means revisiting every caller. Private helpers may
take a precondition, discharged at their call sites (`fill_codes` in
`ldb-inflate`).

## 2. Stepping

The default recipe for a function is

```lean
  unfold f
  step_auto
```

`step_auto` is `step* by agrind` followed, on every goal and as long as one
applies, by the two things `step*` stops at:

- `let (a, b) := v` after a `?` on a function returning a tuple: `case_pair`
  splits the pair, then `step*` again (with a full `simp` first when the
  pattern has a `_`);
- `let x ← if c then a else b; …` (a Rust `let x = if …`): rewrite with
  `ite_bind`, `bind_ok`, `bind_assoc`, then `step*` again.

The `by agrind` matters: `step*` splits on the `ControlFlow` of each `?` but
not on the `Result` it came from, so the callee's postcondition sits behind
`match r with …`; `agrind` case-splits those to discharge overflow side
conditions such as `off + 4 ≤ Usize.max`.

When goals remain:

| Left over | Try |
| --- | --- |
| side conditions or the final goal fail though the facts are "there", many `?`s in a row | `resolve_branches` (turns each `cf = .Continue v` into `r = .Ok v`, substitutes, reduces the matches), then `scalar_tac` or `agrind` |
| `False` goal or several `fun e => …` equalities after a chain of `?`s | `finish_results` (split every `Result` local, `simp_all`, `scalar_tac`) |
| a tail call (`f x` as the last expression): the post is the callee's `r` | `cases r` (or `case_result`) before the solver |
| a single `r = .Ok v` needed explicitly | `have e := ok_of_branch cf_post ‹_›; simp only [e] at r_post` |
| `step*` stops at a `match` on a `u64` with tens of literal arms (`direct_value_at`) | `split` first, then `step_auto` in each case; raise `maxHeartbeats` for that theorem |
| `rename_i h` names the wrong hypothesis | `step*` leaves inaccessible `[> let x ← … <]` markers; refer to hypotheses by type, `‹r1 = _›` |
| derived `PartialEq` on an enum with data has `fail panic` arms | `cases self <;> cases other <;> simp [T.read_discriminant, lift, …]` (441 cases of a 21-variant enum in under 5 s) |
| `scalar_tac` times out (many loop variables) | `set_option maxHeartbeats 1000000 in` on that theorem only |
| a goal left after `step_auto`/`resolve_branches` that some cheap closer would take | `finish_auto` (tries nothing, `simp at *`, `scalar_tac`, `simp_all`, `simp_all <;> scalar_tac`, then `finish_results`); run it under `all_goals (try …)`, since `simp only … at *` can close a goal and the next tactic then fails with "no goals" |
| a postcondition must name the value of a call (`fde_at` returns what `entry_header` computes) | `spec_self_eq` turns `m ⦃ p ⦄` into `m ⦃ r => m = ok r ∧ p r ⦄`; state the fact through a `def` (`HeaderAt self off h := entry_header self off = ok (.Ok h)`) so `simp` leaves it alone |
| an exact result is needed from a known `Ok` (functional specifications) | `ok_post h hx` (the post of `h` at the value `hx : m = ok x`), `exists_ok_of_spec` for "equation form" lemmas `∃ s, f … = ok (.Ok s) ∧ …`; `simp only [branch_ok, branch_err, from_residual_same, Std.bind_ok]` evaluates `?` on a known `Result` (not `simp` lemmas: add `attribute [local simp]` where wanted) |

Two shapes make `step*` slow or stop it, whatever the tactic around it:

- `let x ← if c then ok a else ok b` (a Rust `let x = if c { a } else { b };`
  with plain values). `step_auto` rewrites it with `ite_bind`, which splits the
  proof in two at every such `let`: seven in a row (`ldb-x86`'s `evex`) gave
  128 paths and a timeout at 4M heartbeats. Rewrite with `ite_ok`
  (`(if c then ok a else ok b) = ok (if c then a else b)`) and `bind_ok`
  first, `simp only [ite_ok, Std.bind_ok]`, then step: the value stays one
  `if` term and nothing splits.
- A large `match` on literals (a `u8` opcode with 30 arms, a `u64` with 50).
  `step*` on the whole function ran out of 8M heartbeats after 9 minutes on
  `ldb-cfi`'s `Program::step`. Step the code before the `match` (by hand,
  `step; step; split` per `?`, if needed), then `split` the `match`
  (instant) and run `step_auto` in each arm: 40 s. `step_split` does the
  same automatically for a tree of `if`s and `match`es whose leaves are `ok`
  values (decoder tables written as code).

When the side conditions are small and the contexts large (many bit-field
facts), `step_fast` (`step_auto` with `step*`'s own discharger instead of
`agrind`) is several times faster; keep `step_auto` where a fact sits behind
`match r with …`.

`step*` builds a goal per branch; the order of the goals it leaves changes
when a fact is added to the context (a goal it can now close disappears).
Prefer `all_goals (…)` blocks to per-goal bullets, and list the goals with
`all_goals trace_state` after such a change.

## 3. Loops

Aeneas turns each loop into `f_loop` with a `f_loop.body` returning
`ControlFlow` (`.cont state` / `.done result`); the loop state is a tuple of
every variable the loop changes (a `Copy` struct is flattened into its
fields).

1. Body spec, with the invariant as hypothesis and `LoopPost` as postcondition:

   ```lean
   theorem f_loop.body.spec (… ) (h : inv x) :
       f_loop.body … x ⦃ LoopPost post inv measure x ⦄ := by
     unfold f_loop.body LoopPost   -- and any def used by inv/post
     step_auto
     ...
   ```

   State `post`, `inv` and `measure` through `def`s or lambdas fixed outside;
   written inline, the `match` becomes a different matcher and `exact` rejects
   an identical-looking type.
2. Loop spec: `loop_spec measure inv post body x (fun x hx => body_spec … hx) hinv`
   (`loop_spec` wraps `loop.spec_decr_nat`).
3. If the wrapper `f` is not `@[reducible]`, also state a `@[step]` spec for
   `f_loop` itself, or `step*` stops at the `loop` inside `f`.

Measures used so far: `n - i` for counters; `len - off` for cursors (the Rust
code checks `if next <= off { return Err(NoProgress) }` wherever the step comes
from decoded data, so the decrease is visible in the body);
`8 * input.length - p` for a bit cursor; `out.length - q` for an output
cursor. A loop whose body alone does not terminate (step 0) needs the check
in the wrapper carried into the invariant.

## 4. `&mut` slices, arrays and structs

- A function taking `out: &mut [u8]` becomes one returning `Result (R × Slice U8)`.
  State the spec with a curried postcondition,
  `f … ⦃ (r : R) (t : Slice U8) => … ∧ t.length = out.length ⦄`; `step*`
  destructures it. Several `&mut` arguments give one binder each. "Never
  writes outside the buffer" is that length equation plus the bounds `step*`
  checks at every `Slice.update`/`index_mut_usize`.
- In a loop over a `&mut` slice the slice is part of the state; the invariant
  is `x.1.length = N` with `N` a parameter of the body spec and
  `hN : out.length = N`.
- `Array.update` gives `a = arr.set i x`; read back with `Array.set_val_eq`
  and `list_getElem!_set` (or `mem_set_of_mem` for an invariant stated with
  list membership, `∀ r ∈ regs.val, …`). `Array.index_usize` gives `x = arr.val[i]` (with a
  proof term): convert with `list_getElem_eq_getElem!` before combining with
  invariants stated with `[j]!`. `Array.repeat n x` reads back with
  `array_repeat_getElem!` (give the index as `_` if the goal says `↑1#usize`).
- A lookup `T[b as usize]` in a 256-entry table indexed by a byte is the
  `@[step]` lemma `table_index_u8` (in bounds, value `T.val[b.val]!`);
  `table_index_of_eq` when the index is already in a variable.
- A stack held as an array plus a length (`stack[len] = v; len += 1`): state
  it as the list `(stack.val.take len).reverse` (top first) and use
  `take_set_push`, `take_pop`, `take_peek`, `take_poke` (`ldb-expr`'s `stk`).
- Constant tables: `theorem T_bound : ∀ x ∈ T.val, x.val ≤ 5 := by simp [T]`,
  used as `T_bound _ (by rw [i_post]; exact List.getElem_mem _)`; give the
  element explicitly, `rw` cannot rewrite under the metavariable of `_`.

## 5. Arithmetic

- `Usize` is 32 or 64 bits in the model, so L1 proofs hold on 32-bit hosts
  too, and overflow that cannot happen on 64 bits must still be excluded (two
  of the three defects found so far were 32-bit or odd-input overflows).
- Casts: `Usize.cast_U64_val`, `U64.cast_Usize_val_or`,
  `U64.cast_Usize_val_of_le`, `Usize.MAX_cast_U64_val`, `cast_val_of_lt`,
  `I8_cast_I64_val`, `U8_hcast_I64_val`; the library widenings
  (`U8.cast_Usize_val_eq`, …) are registered for `agrind`.
- `usize_max_ge` (`2^32 - 1 ≤ Usize.max`) and `numBits_ge_32`: put them in the
  context (`have := numBits_ge_32`) before `step*` when shifts or `u32`-sized
  values meet `usize`; `one_shl_usize` gives the value of `1 << l`.
- Byte assembly `b0 ||| (b1 <<< 8)`: `or_shl_eq_add`. Bit bounds:
  `Nat.and_lt_two_pow`, `Nat.or_lt_two_pow`, `shiftRight_lt_two_pow`; a bit
  test `b &&& 2^k ≠ 0`: `and_two_pow_ne_zero`.
- `u64`: `U64_size_eq` (`UScalar.size .U64 = 2^64`), `one_shl_u64`, `not_val`
  (`!x`), `wrap_add` (`wrapping_add` of a sign-extended offset, as an `Int`
  sum mod `2^64`); `u8_cast_usize_lt` for `(b as usize) < 256`.
- Never `bv_decide`, `bv_tac` or `native_decide`: they add non-standard
  axioms and the gate rejects them.

## 6. Pitfalls

| Symptom | Fix |
| --- | --- |
| `step*` fails with `Could not prove: Eq.mpr (… Nonempty E …)` | `instance : Nonempty E` for every error enum |
| goal `∀ e, residual = .Err e → ∃ v, (FromSame E).from e = ok v` after `?` | `from_residual_FromSame_spec` is in Common; add a precondition-free `from_residual_…_spec` per crate-specific `From` impl |
| constants block arithmetic | `@[simp, scalar_tac_simps, grind =, agrind =]` value lemma per constant |
| a postcondition `match r with …` proved by a lemma has a different matcher | name the postcondition with a `def` |
| `step* by agrind; tac` runs `tac` inside the precondition tactic | write `(step* by agrind); tac` or a new line |
| `repeat t` in a macro continues only on the first goal | `repeat'` |
| `first \| a \| b` "succeeds" leaving goals open | end each alternative with `; done` |
| defs in postconditions (`SkipPost`, `NotNoProgress`) block `agrind` | unfold them in the goal before stepping, and `simp only [..] at *` after |
| `IsCStrAt` (from `cstr_at`) lacks the length bound | `IsCStrAt.end_lt : off + s.length < buf.length` (`Proofs/LdbBytes/Read.lean`) |
| a `step*` that took seconds now needs millions of heartbeats | the Rust function duplicated its tail into branches; split the Rust function (section 7) rather than fight the proof |
| `rfl`/`cases` on `ok a = ok b` fails ("dependent elimination") | `Result` is a coinductive interaction tree: `simp at h` (injectivity), then `subst` |
| `maxHeartbeats` exceeded on `cases op <;> step_auto` over a 70-constructor enum, though each case is cheap | the limit counts per declaration: raise it on that theorem (or map the big enum to a small one in the Rust, section 7) |
| another agent's half-written proof breaks your `lake build` | it should not: only files imported from the roots are built (section 1); if it is imported, it was listed too early |

## 7. Rust that keeps proofs cheap

The short list is at the top of `docs/aeneas-notes.md` ("Writing core Rust");
the ones that matter most for proof cost:

- Small functions, one loop each, the loop at the top of its function when it
  returns early.
- No `?` inside an `if`/`match` arm that binds or assigns variables used
  later (`let (a, b) = if c { (f()?, g()?) } else { … }`, `if v >= 5 { pos += 2 }`):
  Aeneas copies the whole rest of the function into every branch and error
  path (`cie_at` was 342 KB of Lean, `parse_header` did not finish in `step*`).
  Move the branchy read into its own small function returning a tuple.
- No long `if`/`else if` chains: use a flat `match` on `const` patterns.
- Loops advance an offset and check `next <= off` explicitly when the step
  comes from decoded data.
- Check bounds once (`read::range_end`), then index at constant offsets from
  the checked base.
- Do not let a private helper depend on its caller's checks for its own
  totality (`special` relied on `opcode >= opcode_base`): pass the checked
  value, or check again.
- Do not rely on a struct's constructor invariant for totality either. The
  Lean function takes any value of the structure, private fields or not:
  `restore_state` indexed `stack[depth - 1]` assuming `depth ≤ 8`, which only
  `UnwindContext::new` guarantees; `EhFrameHdr::entry` multiplied a
  `value_size` only `parse` bounds; `ldb-x86`'s `vex` and friends added to a
  `Prefixes::len` that only `scan_prefixes` bounds. Each needed a check in the
  Rust (`depth == 0 || depth > MAX_STACK`, `checked_mul`,
  `if p.len >= MAX_LEN`) so that the function is total with no precondition.
- Never pass a big enum to a helper that handles only a few of its variants:
  Aeneas expands the `_` arm into every remaining constructor (`ldb-expr`'s
  `binary` and `compare` on the 70-variant `Op` were 600 lines of Lean and a
  4.5-minute proof). Map to a small private enum at the dispatch site.
