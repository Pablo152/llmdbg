/-
Proofs about the helpers of `core/ldb-line/src/lib.rs` (namespace `ldb_core.ldb_line`):
checked addition, LEB128 and fixed-size reads, `cstr_end`, `skip_ulebs`, `unit_bounds` and
`next_unit_offset`.

L1: every `@[step]` theorem is a total-correctness triple with no precondition, so the
function returns `ok` for every input. The postconditions record how far each reader moves,
which the table walks and `LineProgram::step` need for their progress properties.
-/
import Proofs.LdbLine.Util

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_line

@[step]
theorem add.spec (a b : Std.Usize) :
    add a b ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok x => x.val = a.val + b.val
      | .Err e => e = .Truncated ∧ Usize.max < a.val + b.val ⦄ := by
  unfold add
  step*

@[step]
theorem to_usize.spec (v : Std.U64) :
    to_usize v ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok x => x.val = v.val
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold to_usize
  step*

@[step]
theorem leb_error.spec (e : ldb_bytes.leb128.Error) :
    leb_error e ⦃ (e' : Error) => e' ≠ .NoProgress ⦄ := by
  unfold leb_error
  split <;> simp

/-- **`uleb`**: on success the offset moves forward and stays inside the buffer. -/
@[step]
theorem uleb.spec (buf : Slice Std.U8) (off : Std.Usize) :
    uleb buf off ⦃ (r : core.result.Result (Std.U64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => off.val < q.val ∧ q.val ≤ buf.length
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold uleb
  step*
  obtain ⟨_, _⟩ := x
  simp_all

@[step]
theorem sleb.spec (buf : Slice Std.U8) (off : Std.Usize) :
    sleb buf off ⦃ (r : core.result.Result (Std.I64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => off.val < q.val ∧ q.val ≤ buf.length
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold sleb
  step*
  obtain ⟨_, _⟩ := x
  simp_all

/-! ## `uint_le` -/

theorem uint_le_bytes_loop.body.spec (buf : Slice Std.U8) (off n : Std.Usize) (v : Std.U64)
    (i : Std.Usize) (hi : i.val ≤ 8) :
    uint_le_bytes_loop.body buf off n v i ⦃ r =>
      match r with
      | .done r => NotNoProgress r
      | .cont (_, i') => i'.val ≤ 8 ∧ 8 - i'.val < 8 - i.val ⦄ := by
  unfold uint_le_bytes_loop.body NotNoProgress
  step_auto

@[step]
theorem uint_le_bytes.spec (buf : Slice Std.U8) (off n : Std.Usize) :
    uint_le_bytes buf off n ⦃ NotNoProgress ⦄ := by
  unfold uint_le_bytes uint_le_bytes_loop
  apply loop.spec_decr_nat (fun (_, i) => 8 - i.val) (fun (_, i) => i.val ≤ 8)
  · rintro ⟨v, i⟩ hi
    apply WP.spec_mono (uint_le_bytes_loop.body.spec buf off n v i hi)
    rintro (_ | _) h <;> simp_all
  · simp

@[step]
theorem uint_le.spec (buf : Slice Std.U8) (off n : Std.Usize) :
    uint_le buf off n ⦃ NotNoProgress ⦄ := by
  unfold uint_le
  step*
  simp

/-- **`offset_at`**: reads 8 bytes if `offset_size` is 8, else 4. -/
@[step]
theorem offset_at.spec (buf : Slice Std.U8) (off : Std.Usize) (offset_size : Std.U8) :
    offset_at buf off offset_size ⦃ (r : core.result.Result Std.U64 Error) =>
      match r with
      | .Ok _ => off.val + 4 ≤ buf.length
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold offset_at
  step* by agrind

/-- **`cstr_end`**: the offset just past the NUL, inside the buffer and past `off`. -/
@[step]
theorem cstr_end.spec (buf : Slice Std.U8) (off : Std.Usize) :
    cstr_end buf off ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok q => off.val < q.val ∧ q.val ≤ buf.length
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold cstr_end
  step* by agrind
  have e := ok_of_branch cf_post ‹_›
  have e1 := ok_of_branch cf1_post ‹_›
  simp only [e, e1] at *
  have := ldb_bytes.read.IsCStrAt.end_lt ‹_›
  cases r <;> simp_all

/-! ## `skip_ulebs` -/

/-- Invariant of `skip_ulebs`: `p` has not moved back, and is inside the buffer once it moved. -/
def SkipInv (buf : Slice Std.U8) (off : Std.Usize) (n : Std.U8) (st : Std.Usize × Std.U8) :
    Prop :=
  off.val ≤ st.1.val ∧ (st.1.val = off.val ∨ st.1.val ≤ buf.length) ∧ st.2.val ≤ n.val

/-- Postcondition of `skip_ulebs`. -/
def SkipPost (buf : Slice Std.U8) (off : Std.Usize) : core.result.Result Std.Usize Error → Prop
  | .Ok q => off.val ≤ q.val ∧ (q.val = off.val ∨ q.val ≤ buf.length)
  | .Err e => e ≠ .NoProgress

theorem skip_ulebs_loop.body.spec (buf : Slice Std.U8) (off : Std.Usize) (n : Std.U8)
    (p : Std.Usize) (i : Std.U8) (hinv : SkipInv buf off n (p, i)) :
    skip_ulebs_loop.body buf n p i ⦃ LoopPost (SkipPost buf off) (SkipInv buf off n)
      (fun st => n.val - st.2.val) (p, i) ⦄ := by
  obtain ⟨h1, h2, h3⟩ := hinv
  simp only at h1 h2 h3
  unfold skip_ulebs_loop.body LoopPost SkipPost SkipInv
  step_auto

/-- **`skip_ulebs`**: the offset never moves back, and is inside the buffer if it moved. -/
@[step]
theorem skip_ulebs.spec (buf : Slice Std.U8) (off : Std.Usize) (n : Std.U8) :
    skip_ulebs buf off n ⦃ SkipPost buf off ⦄ := by
  unfold skip_ulebs skip_ulebs_loop
  apply loop_spec (fun st => n.val - st.2.val) (SkipInv buf off n)
  · rintro ⟨p, i⟩ h
    exact skip_ulebs_loop.body.spec buf off n p i h
  · simp [SkipInv]

/-! ## Units -/

/-- **`unit_bounds`**: on success the whole unit, `unit_length` field included, lies inside
the section, and it is at least 4 bytes long. -/
@[step]
theorem unit_bounds.spec («section» : Slice Std.U8) (offset : Std.Usize) :
    unit_bounds «section» offset ⦃ (r : core.result.Result UnitBounds Error) =>
      match r with
      | .Ok b => 4 ≤ b.total.val ∧ offset.val + b.total.val ≤ «section».length ∧
          b.offset_size.val ≠ 0
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold unit_bounds
  step* by agrind
  all_goals finish_results

/-- **`next_unit_offset`**: the next unit starts strictly after this one and no further than
the end of the section, so walking the units of a section terminates. -/
@[step]
theorem next_unit_offset.spec («section» : Slice Std.U8) (offset : Std.Usize) :
    next_unit_offset «section» offset ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok n => offset.val < n.val ∧ n.val ≤ «section».length
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold next_unit_offset
  step* by agrind

end ldb_core.ldb_line
