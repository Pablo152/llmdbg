/-
Proofs about the Aeneas translation of `core/ldb-dwarf/src/unit.rs`
(namespace `ldb_core.ldb_dwarf.unit`).

L1: every function is total (no precondition on any `@[step]` triple). On success:

* `initial_length_at` gives an offset size of 4 or 8 and a unit that starts after the length
  field and ends inside the section, so `next_unit_offset` moves strictly forward;
* `header_at` (and so `unit_header_at`, `type_unit_header_at`) gives a header whose entries
  start after `off` and at most at the unit end, which lies inside the section;
* `unit_ref_offset` gives an offset among the unit's entries.
-/
import Proofs.LdbDwarf.Lib

set_option linter.unusedTactic false
set_option linter.unreachableTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_dwarf.unit

/-- What a successful `initial_length_at sec off` guarantees. -/
def ILPost (sec : Slice Std.U8) (off : Std.Usize) (il : InitialLength) : Prop :=
  (il.offset_size.val = 4 ∨ il.offset_size.val = 8) ∧
  off.val + 4 ≤ il.content_off.val ∧
  il.content_off.val ≤ il.«end».val ∧ il.«end».val ≤ sec.length

theorem ILPost.off_lt_end {sec : Slice Std.U8} {off : Std.Usize} {il : InitialLength}
    (h : ILPost sec off il) : off.val < il.«end».val := by
  obtain ⟨_, _, _, _⟩ := h; omega

/-- **`initial_length_at`**: on success the unit lies in `sec` after the length field. -/
@[step]
theorem initial_length_at.spec (sec : Slice Std.U8) (off : Std.Usize) :
    initial_length_at sec off ⦃ (r : core.result.Result InitialLength Error) =>
      match r with
      | .Ok il => ILPost sec off il
      | .Err _ => True ⦄ := by
  unfold initial_length_at
  step* by agrind
  all_goals (simp only [ILPost]; agrind)

/-- **`next_unit_offset`**: strictly past `off`, inside `sec`. -/
@[step]
theorem next_unit_offset.spec (sec : Slice Std.U8) (off : Std.Usize) :
    next_unit_offset sec off ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok e => off.val < e.val ∧ e.val ≤ sec.length
      | .Err _ => True ⦄ := by
  unfold next_unit_offset
  step*
  have e := ok_of_branch cf_post ‹_›
  simp only [e] at r_post
  exact ⟨r_post.off_lt_end, r_post.2.2.2⟩

/-- **`read_offset`**: reads 8 bytes if `offset_size` is 8, else 4, inside `sec`. -/
@[step]
theorem read_offset.spec (sec : Slice Std.U8) (off : Std.Usize) (offset_size : Std.U8) :
    read_offset sec off offset_size ⦃ (r : core.result.Result Std.U64 Error) =>
      match r with
      | .Ok _ => off.val + 4 ≤ sec.length ∧ (offset_size.val = 8 → off.val + 8 ≤ sec.length)
      | .Err _ => True ⦄ := by
  unfold read_offset
  step* by agrind
  all_goals agrind

@[step] theorem UnitHeader.encoding.spec (self : UnitHeader) :
    UnitHeader.encoding self ⦃ (e : form.Encoding) =>
      e = { version := self.version, offset_size := self.offset_size,
            address_size := self.address_size } ⦄ := by
  unfold UnitHeader.encoding; step*
@[step] theorem UnitHeader.is_type_unit.spec (self : UnitHeader) :
    UnitHeader.is_type_unit self ⦃ (_ : Bool) => True ⦄ := by
  unfold UnitHeader.is_type_unit; step*
@[step] theorem UnitHeader.is_skeleton.spec (self : UnitHeader) :
    UnitHeader.is_skeleton self ⦃ (_ : Bool) => True ⦄ := by
  unfold UnitHeader.is_skeleton; step*
@[step] theorem UnitHeader.is_split.spec (self : UnitHeader) :
    UnitHeader.is_split self ⦃ (_ : Bool) => True ⦄ := by
  unfold UnitHeader.is_split; step*

/-- **`unit_ref_offset`**: on success an offset among the unit's entries. -/
@[step]
theorem UnitHeader.unit_ref_offset.spec (self : UnitHeader) (rel : Std.U64) :
    UnitHeader.unit_ref_offset self rel ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok o => self.entries_off.val ≤ o.val ∧ o.val < self.«end».val
      | .Err _ => True ⦄ := by
  unfold UnitHeader.unit_ref_offset
  step*

/-- What a successful `header_at sec off` guarantees. -/
def HeaderPost (sec : Slice Std.U8) (off : Std.Usize) (h : UnitHeader) : Prop :=
  h.offset = off ∧ (h.offset_size.val = 4 ∨ h.offset_size.val = 8) ∧
  (h.address_size.val = 1 ∨ h.address_size.val = 2 ∨ h.address_size.val = 4 ∨
    h.address_size.val = 8) ∧
  off.val < h.entries_off.val ∧ h.entries_off.val ≤ h.«end».val ∧ h.«end».val ≤ sec.length

set_option maxHeartbeats 2000000 in
/-- **`header_at`**: on success the entries start after `off`, at most at the unit end, which
is inside `sec`. -/
@[step]
theorem header_at.spec (sec : Slice Std.U8) (off : Std.Usize) (in_types : Bool) :
    header_at sec off in_types ⦃ (r : core.result.Result UnitHeader Error) =>
      match r with
      | .Ok h => HeaderPost sec off h
      | .Err _ => True ⦄ := by
  unfold header_at
  step* by agrind
  simp only [ite_bind, bind_ok]
  step* by agrind
  all_goals (resolve_branches; simp only [HeaderPost, ILPost] at *; first | scalar_tac | agrind)

@[step]
theorem unit_header_at.spec (info : Slice Std.U8) (off : Std.Usize) :
    unit_header_at info off ⦃ (r : core.result.Result UnitHeader Error) =>
      match r with
      | .Ok h => HeaderPost info off h
      | .Err _ => True ⦄ := by
  unfold unit_header_at; step*

@[step]
theorem type_unit_header_at.spec (types : Slice Std.U8) (off : Std.Usize) :
    type_unit_header_at types off ⦃ (r : core.result.Result UnitHeader Error) =>
      match r with
      | .Ok h => HeaderPost types off h
      | .Err _ => True ⦄ := by
  unfold type_unit_header_at; step*

end ldb_core.ldb_dwarf.unit
