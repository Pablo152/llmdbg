# Proof guide

How to prove a core crate at L1 (and beyond), distilled from the proofs of
`ldb-bytes`, `ldb-elf`, `ldb-inflate`, `ldb-line` and `ldb-dwarf`. The
per-crate "Proof notes" sections of `docs/aeneas-notes.md` hold the details and
the history; this is the short version. Everything named here lives in
`proofs/Proofs/Common/` (imported as `Proofs.Common`) unless a path says
otherwise.

## 1. Workflow for a new crate

1. Add the crate to `core/GATED`, run `scripts/check.sh --update`, and check
   that the merged translation has no Aeneas error and no `axiom` (the gate
   fails otherwise). Review the new Lean in `proofs/Generated/LdbCore.lean`;
   the crate's items are under `ldb_core.<crate>.<module>`.
2. Create `proofs/Proofs/<Crate>/` with one Lean file per Rust module, plus:
   - `Lib.lean` or `Util.lean` first: `instance : Nonempty Error` for every
     error enum of the crate, the `?` spec for each crate-specific `From`
     impl (`from_residual_read_spec`, copy it from `LdbElf/Elf.lean`), and
     `@[simp, scalar_tac_simps, grind =, agrind =]` value lemmas for every
     `const` the code does arithmetic or matches with (Aeneas makes constants
     `@[irreducible]`). It imports `Proofs.LdbBytes.Read` (which imports
     `Proofs.Common`) and, if the crate reads LEB128, `Proofs.LdbBytes.Leb128`
     (`read_unsigned_spec'`/`read_signed_spec'` are `@[step]` there).
   - `Derived.lean`: specs of the derived `Clone`/`PartialEq` impls.
   - `Total.lean`: the plain L1 statements, one per public function,
     `theorem f_total … : Total (f …) := total_of_spec (f.spec …)`.
3. Create `proofs/AxiomCheck/<Crate>.lean`: `import AxiomCheck.Tool` and the
   crate's `Total`, list the main theorems with `#assert_standard_axioms`, and
   end with `#assert_standard_axioms_in_modules Proofs.<Crate>`. The
   `AxiomCheck` library is a glob, so the gate picks the file up with no
   other change.
4. `cd proofs && lake build Proofs.<Crate>.<File>` while working
   (`lake env lean <file>` for a single file with prebuilt imports); finish
   with `scripts/check.sh`.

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
  and `list_getElem!_set`. `Array.index_usize` gives `x = arr.val[i]` (with a
  proof term): convert with `list_getElem_eq_getElem!` before combining with
  invariants stated with `[j]!`. `Array.repeat n x` reads back with
  `array_repeat_getElem!` (give the index as `_` if the goal says `↑1#usize`).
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
  `Nat.and_lt_two_pow`, `Nat.or_lt_two_pow`, `shiftRight_lt_two_pow`.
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
