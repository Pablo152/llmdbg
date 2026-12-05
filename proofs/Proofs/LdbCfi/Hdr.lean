/-
Proofs about `core/ldb-cfi/src/hdr.rs` (namespace `ldb_core.ldb_cfi.hdr`): `.eh_frame_hdr`
parsing, its binary search, and `find_fde`.

L1: every function is total, for every `EhFrameHdr` value (not only those `parse` builds).
Beyond that:
* `count_at_most` (the binary search) terminates (`hi - lo` decreases) and keeps
  `lo ≤ hi ≤ fde_count`, so every `entry(mid)` it makes has `mid < fde_count`, and its result
  is at most `fde_count`; `lookup`'s `entry(n - 1)` is in range too.
* `find_fde` returns `some off` only if `fde_at off` (on `.eh_frame`) is an FDE whose range
  contains `pc`, whatever the header's table holds (unsorted, hostile, pointing anywhere):
  the table only proposes a candidate, which is parsed and checked.
-/
import Proofs.LdbCfi.Entry

set_option linter.unreachableTactic false
set_option linter.unusedTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_cfi.hdr

@[step]
theorem table_encoding_fixed.spec (enc : Std.U8) :
    table_encoding_fixed enc ⦃ (_ : Bool) => True ⦄ := by
  unfold table_encoding_fixed; step*

@[step]
theorem read_count.spec (data : Slice Std.U8) (p : Std.Usize) (enc : Std.U8)
    (ctx : pointer.PointerContext) :
    read_count data p enc ctx ⦃ (_ : core.result.Result (Std.U64 × Std.Usize) Error) => True ⦄ := by
  unfold read_count; step*

@[step]
theorem table_layout.spec (data : Slice Std.U8) (table : Std.Usize) (count : Std.U64)
    (count_enc table_enc address_size : Std.U8) :
    table_layout data table count count_enc table_enc address_size
    ⦃ (_ : core.result.Result (Std.Usize × Bool) Error) => True ⦄ := by
  unfold table_layout
  step_auto
  all_goals finish_auto

@[step]
theorem EhFrameHdr.parse.spec (data : Slice Std.U8) (address : Std.U64) (address_size : Std.U8) :
    EhFrameHdr.parse data address address_size
    ⦃ (_ : core.result.Result EhFrameHdr Error) => True ⦄ := by
  unfold EhFrameHdr.parse
  step_auto

@[step]
theorem EhFrameHdr.impl.header.spec (self : EhFrameHdr) :
    EhFrameHdr.impl.header self ⦃ (h : HdrHeader) => h = self.header ⦄ := by
  unfold EhFrameHdr.impl.header; step*

/-- **`entry`**: total for every header (the entry size `2 * value_size` is computed with
`checked_mul`; it used to be an unchecked `2 * value_size`). Index `i` is accepted only when
`i < fde_count`. -/
@[step]
theorem EhFrameHdr.entry.spec (self : EhFrameHdr) (i : Std.U64) :
    EhFrameHdr.entry self i ⦃ (r : core.result.Result (Std.U64 × Std.U64) Error) =>
      match r with
      | .Ok _ => i.val < self.header.fde_count.val
      | .Err _ => True ⦄ := by
  unfold EhFrameHdr.entry
  step_auto
  all_goals (try resolve_branches)
  all_goals finish_auto

/-- Invariant of the binary search: `lo ≤ hi ≤ fde_count`. -/
def SearchInv (n : Std.U64) (st : Std.U64 × Std.U64) : Prop :=
  st.1.val ≤ st.2.val ∧ st.2.val ≤ n.val

/-- Result of the binary search: at most `fde_count`. -/
def SearchPost (n : Std.U64) : core.result.Result Std.U64 Error → Prop
  | .Ok k => k.val ≤ n.val
  | .Err _ => True

theorem EhFrameHdr.count_at_most_loop.body.spec (s : Slice Std.U8)
    (pc : pointer.PointerContext) (i i1 i2 i3 : Std.U8) (p : pointer.Pointer) (hi : Std.U64)
    (i4 i5 : Std.Usize) (b : Bool) (pc1 lo hi1 : Std.U64) (hinv : SearchInv hi (lo, hi1)) :
    EhFrameHdr.count_at_most_loop.body s pc i i1 i2 i3 p hi i4 i5 b pc1 lo hi1
    ⦃ LoopPost (SearchPost hi) (SearchInv hi) (fun st => st.2.val - st.1.val) (lo, hi1) ⦄ := by
  unfold SearchInv at hinv
  unfold EhFrameHdr.count_at_most_loop.body LoopPost SearchPost SearchInv
  step_auto
  all_goals (try resolve_branches)
  all_goals finish_auto

/-- **The binary search** terminates, and its result is at most `fde_count`. -/
@[step]
theorem EhFrameHdr.count_at_most.spec (self : EhFrameHdr) (pc : Std.U64) :
    EhFrameHdr.count_at_most self pc ⦃ SearchPost self.header.fde_count ⦄ := by
  unfold EhFrameHdr.count_at_most EhFrameHdr.count_at_most_loop
  apply loop_spec (fun st => st.2.val - st.1.val) (SearchInv self.header.fde_count)
  · rintro ⟨lo, hi1⟩ h
    exact EhFrameHdr.count_at_most_loop.body.spec _ _ _ _ _ _ _ _ _ _ _ _ lo hi1 h
  · exact ⟨by simp, le_refl _⟩

@[step]
theorem EhFrameHdr.lookup.spec (self : EhFrameHdr) (pc : Std.U64) :
    EhFrameHdr.lookup self pc
    ⦃ (_ : core.result.Result (Option (Std.U64 × Std.U64)) Error) => True ⦄ := by
  unfold EhFrameHdr.lookup
  step_auto
  all_goals (try resolve_branches)
  all_goals (try simp only [SearchPost] at *)
  all_goals finish_auto

/-- **`find_fde`**: `some off` only for an FDE at `off` in `eh_frame` that covers `pc`. -/
@[step]
theorem find_fde.spec (hdr : EhFrameHdr) (eh_frame : FrameSection) (pc : Std.U64) :
    find_fde hdr eh_frame pc ⦃ LinearPost eh_frame pc ⦄ := by
  unfold find_fde
  step_auto
  all_goals (try resolve_branches)
  all_goals (try simp only [LinearPost] at *)
  all_goals (try finish_auto)
  all_goals exact ⟨_, _, r2_post.1, b_post.mp ‹_›⟩

end ldb_core.ldb_cfi.hdr
