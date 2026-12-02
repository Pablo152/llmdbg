/-
Proofs about the Aeneas translation of `core/ldb-dwarf/src/form.rs`
(namespace `ldb_core.ldb_dwarf.form`).

L1: every function is total (no precondition on any `@[step]` triple). `value_at` handles
`DW_FORM_indirect` by reading the actual form and calling `direct_value_at`, which has no
`DW_FORM_indirect` case: there is no recursion, so no unbounded chain of indirect forms.

On success, `value_at sec off form ic enc = Ok (v, next)`:

* `off ≤ next`, and if the value took any bytes (`off < next`) they lie in `sec`
  (`next ≤ sec.length`); only `DW_FORM_flag_present` and `DW_FORM_implicit_const` take none;
* a block, expression or inline string `(p, len)` in `v` lies in `sec` (`p + len ≤ sec.length`).
-/
import Proofs.LdbDwarf.Lib

set_option linter.unusedTactic false
set_option linter.unreachableTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_dwarf.form

/-- The bytes an attribute value refers to in the entry's section lie inside its first `n`
bytes. Only blocks, expressions and inline strings refer to bytes. -/
def AttrValue.InBounds (n : Nat) : AttrValue → Prop
  | .Block p l => p.val + l.val ≤ n
  | .Exprloc p l => p.val + l.val ≤ n
  | .InlineString p l => p.val + l.val ≤ n
  | _ => True

/-- What a successful decode at `off` in `sec` guarantees about the value and the next
offset. -/
def ValuePost (sec : Slice Std.U8) (off : Std.Usize) (v : AttrValue) (next : Std.Usize) : Prop :=
  off.val ≤ next.val ∧ (off.val < next.val → next.val ≤ sec.length) ∧ v.InBounds sec.length

@[step]
theorem ref_addr_size.spec (enc : Encoding) :
    ref_addr_size enc ⦃ (_ : Std.U8) => True ⦄ := by
  unfold ref_addr_size; step*

@[step]
theorem fixed.spec (sec : Slice Std.U8) (off : Std.Usize) (size : Std.U8) :
    fixed sec off size ⦃ (r : core.result.Result (Std.U64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, p) => off.val < p.val ∧ p.val ≤ sec.length
      | .Err _ => True ⦄ := by
  unfold fixed
  step_auto
  all_goals (resolve_branches; first | scalar_tac | agrind)

@[step]
theorem counted_fixed.spec (sec : Slice Std.U8) (off : Std.Usize) (size : Std.U8) :
    counted_fixed sec off size ⦃ (r : core.result.Result (Std.Usize × Std.Usize × Std.Usize) Error) =>
      match r with
      | .Ok (p, len, e) => off.val < p.val ∧ e.val = p.val + len.val ∧ e.val ≤ sec.length
      | .Err _ => True ⦄ := by
  unfold counted_fixed
  step_auto
  all_goals (resolve_branches; first | scalar_tac | agrind)

@[step]
theorem counted_uleb.spec (sec : Slice Std.U8) (off : Std.Usize) :
    counted_uleb sec off ⦃ (r : core.result.Result (Std.Usize × Std.Usize × Std.Usize) Error) =>
      match r with
      | .Ok (p, len, e) => off.val < p.val ∧ e.val = p.val + len.val ∧ e.val ≤ sec.length
      | .Err _ => True ⦄ := by
  unfold counted_uleb
  step_auto
  all_goals (resolve_branches; first | scalar_tac | agrind)

set_option maxHeartbeats 4000000 in
/-- **`direct_value_at`** (every form but `DW_FORM_indirect`). -/
@[step]
theorem direct_value_at.spec (sec : Slice Std.U8) (off : Std.Usize) (form : Std.U64)
    (implicit_const : Std.I64) (enc : Encoding) :
    direct_value_at sec off form implicit_const enc
      ⦃ (r : core.result.Result (AttrValue × Std.Usize) Error) =>
      match r with
      | .Ok (v, next) => ValuePost sec off v next
      | .Err _ => True ⦄ := by
  unfold direct_value_at
  split
  all_goals step_auto
  all_goals
    resolve_branches
    try simp only [ValuePost, AttrValue.InBounds] at *
    try have := ldb_bytes.read.IsCStrAt.end_lt ‹ldb_bytes.read.IsCStrAt _ _ _›
    first | scalar_tac | agrind

/-- **`value_at`**: total for every form, including `DW_FORM_indirect`, which is resolved
by one call to `direct_value_at` (no recursion). -/
@[step]
theorem value_at.spec (sec : Slice Std.U8) (off : Std.Usize) (form : Std.U64)
    (implicit_const : Std.I64) (enc : Encoding) :
    value_at sec off form implicit_const enc
      ⦃ (r : core.result.Result (AttrValue × Std.Usize) Error) =>
      match r with
      | .Ok (v, next) => ValuePost sec off v next
      | .Err _ => True ⦄ := by
  unfold value_at
  step_auto
  all_goals
    resolve_branches
    try simp only [ValuePost] at *
    first | scalar_tac | agrind

/-- **`skip_value`**: the offset after the value, at or past `off`, inside `sec` if past. -/
@[step]
theorem skip_value.spec (sec : Slice Std.U8) (off : Std.Usize) (form : Std.U64) (enc : Encoding) :
    skip_value sec off form enc ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok next => off.val ≤ next.val ∧ (off.val < next.val → next.val ≤ sec.length)
      | .Err _ => True ⦄ := by
  unfold skip_value
  step_auto
  all_goals
    resolve_branches
    try simp only [ValuePost] at *
    first | scalar_tac | agrind

end ldb_core.ldb_dwarf.form
