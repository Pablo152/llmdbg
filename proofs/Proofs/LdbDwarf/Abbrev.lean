/-
Proofs about the Aeneas translation of `core/ldb-dwarf/src/abbrev.rs`
(namespace `ldb_core.ldb_dwarf.abbrev`).

L1: every function is total (no precondition on any `@[step]` triple). The walks over a table
(`specs_end`, `scan_table`, `fill_slots`, `find_linear`) terminate because every declaration
and every attribute specification takes at least one byte (`decl_at`, `spec_at` return an
offset strictly past their input), and `index_table` writes only inside the caller's slots,
returning a slice of the same length. On success:

* `decl_at`/`spec_at`/`specs_end` give offsets strictly past the input, inside the section;
* `scan_table` gives a table end past `start`, inside the section, and a count below the
  section length;
* `find_linear` and `Abbrevs::lookup` give a declaration with exactly the requested code
  (the index is trusted only for speed: a wrong slot is detected, never followed blindly).
-/
import Proofs.LdbDwarf.Lib

set_option linter.unusedTactic false
set_option linter.unreachableTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_dwarf.abbrev

/-- **`decl_at`**: on success the attribute specifications start past `off`, inside
`abbrev`; a declaration has a nonzero code. -/
@[step]
theorem decl_at.spec («abbrev» : Slice Std.U8) (off : Std.Usize) :
    decl_at «abbrev» off ⦃ (r : core.result.Result (Option AbbrevDecl) Error) =>
      match r with
      | .Ok (some d) => d.offset = off ∧ d.code.val ≠ 0 ∧ off.val < d.specs_off.val ∧
          d.specs_off.val ≤ «abbrev».length
      | .Ok none => off.val < «abbrev».length
      | .Err _ => True ⦄ := by
  unfold decl_at
  step_auto

/-- **`spec_at`**: on success the next specification (or, at the `(0, 0)` pair, its end) is at
least two bytes past `off`, inside `abbrev`. -/
@[step]
theorem spec_at.spec («abbrev» : Slice Std.U8) (off : Std.Usize) :
    spec_at «abbrev» off ⦃ (r : core.result.Result (Option AttrSpec) Error) =>
      match r with
      | .Ok (some s) => off.val + 2 ≤ s.next.val ∧ s.next.val ≤ «abbrev».length
      | .Ok none => off.val + 2 ≤ «abbrev».length
      | .Err _ => True ⦄ := by
  unfold spec_at
  step_auto

/-! ### `specs_end` -/

theorem specs_end_loop.body.spec («abbrev» : Slice Std.U8) (start off : Std.Usize)
    (h : start.val ≤ off.val) :
    specs_end_loop.body «abbrev» off ⦃ r =>
      match r with
      | .done (.Ok e) => start.val + 2 ≤ e.val ∧ e.val ≤ «abbrev».length
      | .done (.Err _) => True
      | .cont off' => start.val ≤ off'.val ∧
          «abbrev».length - off'.val < «abbrev».length - off.val ⦄ := by
  unfold specs_end_loop.body
  step_auto

/-- **`specs_end`**: on success the offset just past the `(0, 0)` pair, at least two bytes past
`specs_off` and inside `abbrev`. -/
@[step]
theorem specs_end.spec («abbrev» : Slice Std.U8) (specs_off : Std.Usize) :
    specs_end «abbrev» specs_off ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok e => specs_off.val + 2 ≤ e.val ∧ e.val ≤ «abbrev».length
      | .Err _ => True ⦄ := by
  unfold specs_end specs_end_loop
  apply loop.spec_decr_nat (fun off : Std.Usize => «abbrev».length - off.val)
    (fun off => specs_off.val ≤ off.val)
  · intro off h
    apply WP.spec_mono (specs_end_loop.body.spec «abbrev» specs_off off h)
    rintro (_ | ⟨_ | _⟩) <;> simp
  · exact le_refl _

/-! ### `scan_table` -/

/-- What a successful `scan_table «abbrev» start` guarantees. -/
def ScanPost («abbrev» : Slice Std.U8) (start : Std.Usize) (t : AbbrevTableInfo) : Prop :=
  start.val < t.«end».val ∧ t.«end».val ≤ «abbrev».length ∧ t.count.val ≤ «abbrev».length

theorem scan_table_loop.body.spec («abbrev» : Slice Std.U8) (start : Std.Usize)
    (off count : Std.Usize) (max_code : Std.U64) (sequential : Bool)
    (h : start.val ≤ off.val ∧ count.val ≤ «abbrev».length) :
    scan_table_loop.body «abbrev» off count max_code sequential ⦃ r =>
      match r with
      | .done (.Ok t) => ScanPost «abbrev» start t
      | .done (.Err _) => True
      | .cont (off', count', _, _) => (start.val ≤ off'.val ∧ count'.val ≤ «abbrev».length) ∧
          «abbrev».length - off'.val < «abbrev».length - off.val ⦄ := by
  unfold scan_table_loop.body
  step_auto
  resolve_branches; simp only [ScanPost] at *; scalar_tac

/-- **`scan_table`**: on success the table ends past `start`, inside `abbrev`, and has fewer
declarations than the section has bytes. -/
@[step]
theorem scan_table.spec («abbrev» : Slice Std.U8) (start : Std.Usize) :
    scan_table «abbrev» start ⦃ (r : core.result.Result AbbrevTableInfo Error) =>
      match r with
      | .Ok t => ScanPost «abbrev» start t
      | .Err _ => True ⦄ := by
  unfold scan_table scan_table_loop
  apply loop.spec_decr_nat
    (fun (x : Std.Usize × Std.Usize × Std.U64 × Bool) => «abbrev».length - x.1.val)
    (fun x => start.val ≤ x.1.val ∧ x.2.1.val ≤ «abbrev».length)
  · rintro ⟨off, count, mc, sq⟩ h
    apply WP.spec_mono (scan_table_loop.body.spec «abbrev» start off count mc sq h)
    rintro (⟨_, _, _, _⟩ | ⟨_ | _⟩) <;> simp
  · simp

/-! ### `clear_slots`, `fill_slots`, `index_table` -/

theorem clear_slots_loop.body.spec (slots : Slice Std.Usize) (n : Nat) (i : Std.Usize)
    (h : slots.length = n) :
    clear_slots_loop.body slots i ⦃ r =>
      match r with
      | .done s => s.length = n
      | .cont (s, i') => s.length = n ∧ n - i'.val < n - i.val ⦄ := by
  unfold clear_slots_loop.body
  step*

/-- **`clear_slots`** is total and keeps the length. -/
@[step]
theorem clear_slots.spec (slots : Slice Std.Usize) :
    clear_slots slots ⦃ (s : Slice Std.Usize) => s.length = slots.length ⦄ := by
  unfold clear_slots clear_slots_loop
  apply loop.spec_decr_nat
    (fun (x : Slice Std.Usize × Std.Usize) => slots.length - x.2.val)
    (fun x => x.1.length = slots.length)
  · rintro ⟨s, i⟩ h
    apply WP.spec_mono (clear_slots_loop.body.spec s slots.length i h)
    rintro (_ | ⟨_, _⟩) <;> simp_all
  · rfl

theorem fill_slots_loop.body.spec («abbrev» : Slice Std.U8) (n : Nat) (slots : Slice Std.Usize)
    (off : Std.Usize) (complete : Bool) (h : slots.length = n) :
    fill_slots_loop.body «abbrev» slots off complete ⦃ r =>
      match r with
      | .done (_, s) => s.length = n
      | .cont (s, off', _) => s.length = n ∧
          «abbrev».length - off'.val < «abbrev».length - off.val ⦄ := by
  unfold fill_slots_loop.body
  step_auto
  all_goals (resolve_branches; scalar_tac)

/-- **`fill_slots`** is total and keeps the length of the slots. -/
@[step]
theorem fill_slots.spec («abbrev» : Slice Std.U8) (start : Std.Usize) (slots : Slice Std.Usize) :
    fill_slots «abbrev» start slots ⦃ (r : (core.result.Result Bool Error) × Slice Std.Usize) =>
      r.2.length = slots.length ⦄ := by
  unfold fill_slots fill_slots_loop
  apply loop.spec_decr_nat
    (fun (x : Slice Std.Usize × Std.Usize × Bool) => «abbrev».length - x.2.1.val)
    (fun x => x.1.length = slots.length)
  · rintro ⟨s, off, c⟩ h
    apply WP.spec_mono (fill_slots_loop.body.spec «abbrev» slots.length s off c h)
    rintro (⟨_, _, _⟩ | ⟨_, _⟩) <;> simp_all
  · rfl

/-- **`index_table`** is total and returns the slots with their length unchanged. -/
@[step]
theorem index_table.spec («abbrev» : Slice Std.U8) (start : Std.Usize) (slots : Slice Std.Usize) :
    index_table «abbrev» start slots ⦃ (r : (core.result.Result Bool Error) × Slice Std.Usize) =>
      r.2.length = slots.length ⦄ := by
  unfold index_table
  step*

/-! ### Lookup -/

theorem find_linear_loop.body.spec («abbrev» : Slice Std.U8) (code : Std.U64) (off : Std.Usize) :
    find_linear_loop.body «abbrev» code off ⦃ r =>
      match r with
      | .done (.Ok d) => d.code = code
      | .done (.Err _) => True
      | .cont off' => «abbrev».length - off'.val < «abbrev».length - off.val ⦄ := by
  unfold find_linear_loop.body
  step_auto

/-- **`find_linear`**: on success the declaration has code `code`. -/
@[step]
theorem find_linear.spec («abbrev» : Slice Std.U8) (start : Std.Usize) (code : Std.U64) :
    find_linear «abbrev» start code ⦃ (r : core.result.Result AbbrevDecl Error) =>
      match r with
      | .Ok d => d.code = code
      | .Err _ => True ⦄ := by
  unfold find_linear find_linear_loop
  apply loop.spec_decr_nat (fun off : Std.Usize => «abbrev».length - off.val) (fun _ => True)
  · intro off _
    apply WP.spec_mono (find_linear_loop.body.spec «abbrev» code off)
    rintro (_ | ⟨_ | _⟩) <;> simp_all
  · trivial

@[step] theorem Abbrevs.unindexed.spec (data : Slice Std.U8) (start : Std.Usize) :
    Abbrevs.unindexed data start ⦃ (a : Abbrevs) => a.data = data ∧ a.start = start ⦄ := by
  unfold Abbrevs.unindexed; step*

@[step] theorem Abbrevs.indexed.spec (data : Slice Std.U8) (start : Std.Usize)
    (slots : Slice Std.Usize) (complete : Bool) :
    Abbrevs.indexed data start slots complete ⦃ (a : Abbrevs) =>
      a = { data, start, slots, complete } ⦄ := by
  unfold Abbrevs.indexed; step*

/-- **`Abbrevs::lookup`** is total for every `Abbrevs` value, whatever its slots hold; on
success the declaration has code `code`. -/
@[step]
theorem Abbrevs.lookup.spec (self : Abbrevs) (code : Std.U64) :
    Abbrevs.lookup self code ⦃ (r : core.result.Result AbbrevDecl Error) =>
      match r with
      | .Ok d => d.code = code
      | .Err _ => True ⦄ := by
  unfold Abbrevs.lookup
  step_auto

end ldb_core.ldb_dwarf.abbrev
