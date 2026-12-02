/-
Proofs about the Aeneas translation of `core/ldb-inflate/src/zlib.rs`
(namespace `ldb_core.ldb_inflate.zlib`).

L1: `check_header`, `u32_be` and `zlib_decompress` are total for all arguments, and
`zlib_decompress` returns `out` with its length unchanged. On success the returned stream
length is inside the input.
-/
import Proofs.LdbInflate.Inflate
import Proofs.LdbInflate.Adler

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_inflate.zlib

/-- **`check_header`** is total. -/
@[step]
theorem check_header.spec (cmf flg : Std.U8) :
    check_header cmf flg ⦃ (_ : core.result.Result Unit Error) => True ⦄ := by
  unfold check_header
  step*

/-- **`u32_be`** is total; on success the four bytes are inside the input. -/
@[step]
theorem u32_be.spec (input : Slice Std.U8) (off : Std.Usize) :
    u32_be input off ⦃ (r : core.result.Result Std.U32 Error) =>
      match r with
      | .Ok _ => off.val + 4 ≤ input.length
      | .Err _ => True ⦄ := by
  unfold u32_be
  step*

/-- **`zlib_decompress`** is total for all arguments and returns `out` with its length
unchanged; a returned stream length is at most `input.length`. -/
@[step]
theorem zlib_decompress.spec (input out : Slice Std.U8) :
    zlib_decompress input out ⦃ (r : core.result.Result Std.Usize Error) (t : Slice Std.U8) =>
      (match r with
       | .Ok n => n.val ≤ input.length
       | .Err _ => True) ∧ t.length = out.length ⦄ := by
  have hUm := usize_max_ge
  unfold zlib_decompress
  step*
  all_goals have e1 := ok_of_branch cf1_post ‹_›
  all_goals simp only [e1] at r1_post
  · scalar_tac
  all_goals have e2 := ok_of_branch cf2_post ‹_›
  all_goals simp only [e2] at r2_post
  · scalar_tac
  · exact ⟨by scalar_tac, r1_post1⟩

end ldb_core.ldb_inflate.zlib
