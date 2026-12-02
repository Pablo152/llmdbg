/-
Proofs about the helpers of `core/ldb-expr/src/lib.rs` (namespace `ldb_core.ldb_expr`):
LEB128 wrappers, `Encoding`, `uint_at`, `le_bytes`.

L1: every `@[step]` theorem is a total-correctness triple with no precondition. The
postconditions record how far each reader moves (`off < q ≤ buf.length`), which `op_at`
needs for its progress and bounds properties.
-/
import Proofs.LdbExpr.Util

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_expr

@[step]
theorem leb_error.spec (e : ldb_bytes.leb128.Error) :
    leb_error e ⦃ (e' : Error) => e' ≠ .OutOfFuel ⦄ := by
  unfold leb_error
  split <;> simp

/-- **`uleb`**: on success the offset moves forward and stays inside the buffer. -/
@[step]
theorem uleb.spec (buf : Slice Std.U8) (off : Std.Usize) :
    uleb buf off ⦃ (r : core.result.Result (Std.U64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => off.val < q.val ∧ q.val ≤ buf.length
      | .Err e => e ≠ .OutOfFuel ⦄ := by
  unfold uleb
  step*
  split_pairs
  simp_all

@[step]
theorem sleb.spec (buf : Slice Std.U8) (off : Std.Usize) :
    sleb buf off ⦃ (r : core.result.Result (Std.I64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => off.val < q.val ∧ q.val ≤ buf.length
      | .Err e => e ≠ .OutOfFuel ⦄ := by
  unfold sleb
  step*
  split_pairs
  simp_all

@[step]
theorem Encoding.is_valid.spec (enc : Encoding) :
    Encoding.is_valid enc ⦃ (_ : Bool) => True ⦄ := by
  unfold Encoding.is_valid
  split_ifs <;> simp

@[step]
theorem Encoding.ref_size.spec (enc : Encoding) :
    Encoding.ref_size enc ⦃ (_ : Std.U8) => True ⦄ := by
  unfold Encoding.ref_size
  split_ifs <;> simp

/-- **`uint_at`**: on success the offset moves forward and stays inside the buffer. -/
@[step]
theorem uint_at.spec (buf : Slice Std.U8) (off : Std.Usize) (size : Std.U8) :
    uint_at buf off size ⦃ (r : core.result.Result (Std.U64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => off.val < q.val ∧ q.val ≤ buf.length
      | .Err e => e ≠ .OutOfFuel ⦄ := by
  unfold uint_at
  step_auto

/-! ## `le_bytes` -/

theorem le_bytes_loop_loop.body.spec (buf : Slice Std.U8) (e : Std.Usize) (v : Std.U64)
    (shift : Std.U32) (i : Std.Usize) :
    le_bytes_loop_loop.body buf e v shift i ⦃ LoopPost NoFuel (fun _ => True)
      (fun (x : Std.U64 × Std.U32 × Std.Usize) => e.val - x.2.2.val) (v, shift, i) ⦄ := by
  unfold le_bytes_loop_loop.body LoopPost NoFuel
  step_auto

@[step]
theorem le_bytes_loop_loop.spec (buf : Slice Std.U8) (e : Std.Usize) (v : Std.U64)
    (shift : Std.U32) (i : Std.Usize) :
    le_bytes_loop_loop buf e v shift i ⦃ NoFuel ⦄ := by
  unfold le_bytes_loop_loop
  apply loop_spec (fun (x : Std.U64 × Std.U32 × Std.Usize) => e.val - x.2.2.val)
    (fun _ => True) NoFuel _ (v, shift, i) _ trivial
  rintro ⟨v', s', i'⟩ _
  exact le_bytes_loop_loop.body.spec buf e v' s' i'

@[step]
theorem le_bytes.spec (buf : Slice Std.U8) (off : Std.Usize) (n : Std.U8) :
    le_bytes buf off n ⦃ NoFuel ⦄ := by
  unfold le_bytes
  step_auto <;> simp_all

end ldb_core.ldb_expr
