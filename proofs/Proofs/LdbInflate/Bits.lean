/-
Proofs about the Aeneas translation of `core/ldb-inflate/src/bits.rs`
(`Generated/LdbInflate.lean`, namespace `ldb_core.ldb_inflate.bits`).

L1: every function is total for all arguments (each `@[step]` triple has no precondition).
The postconditions record what the callers need for their own totality and termination
proofs: a successful `consume`/`get` moves the bit position forward by exactly `n` and
stays inside the input (`≤ 8 * input.length`), and `get` returns a value below `2^n`.
-/
import Proofs.LdbInflate.Lib

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_inflate.bits

/-- **`bit_len`**: `8 * input.length`, or `Err` iff that overflows `usize`. -/
@[step]
theorem bit_len.spec (input : Slice Std.U8) :
    bit_len input ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok n => n.val = input.length * 8
      | .Err _ => Usize.max < input.length * 8 ⦄ := by
  unfold bit_len
  step*

@[step]
theorem byte_or_zero.spec (input : Slice Std.U8) (i : Std.Usize) :
    byte_or_zero input i ⦃ (_ : Std.U64) => True ⦄ := by
  unfold byte_or_zero
  step*

@[step]
theorem byte_at_or_zero.spec (input : Slice Std.U8) (base k : Std.Usize) :
    byte_at_or_zero input base k ⦃ (_ : Std.U64) => True ⦄ := by
  unfold byte_at_or_zero
  step*

/-- **`word_at`** is total. -/
@[step]
theorem word_at.spec (input : Slice Std.U8) (b : Std.Usize) :
    word_at input b ⦃ (_ : Std.U64) => True ⦄ := by
  unfold word_at
  step*

/-- **`peek`** is total. -/
@[step]
theorem peek.spec (input : Slice Std.U8) (pos : Std.Usize) :
    peek input pos ⦃ (_ : Std.U64) => True ⦄ := by
  unfold peek
  step*

/-- **`consume`**: `Ok (pos + n)` iff the input holds `n` more bits after `pos`. -/
@[step]
theorem consume.spec (input : Slice Std.U8) (pos n : Std.Usize) :
    consume input pos n ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok q => q.val = pos.val + n.val ∧ q.val ≤ input.length * 8
      | .Err _ => True ⦄ := by
  unfold consume
  step* by agrind

/-- **`low_bits`**: below `2^n` when `n < 32`. -/
@[step]
theorem low_bits.spec (v : Std.U64) (n : Std.U32) :
    low_bits v n ⦃ (x : Std.U32) => n.val < 32 → x.val < 2^n.val ⦄ := by
  unfold low_bits
  step*
  all_goals
    have hn : n.val < 32 := by scalar_tac
    have hs : U32.size = 2^32 := by simp [U32.size, U32.numBits]
    have h1 : i1.val = 2^n.val := by
      rw [i1_post, hs, Nat.one_shiftLeft]
      exact Nat.mod_eq_of_lt (Nat.pow_lt_pow_right (by decide) hn)
  · have := Nat.one_le_two_pow (n := n.val)
    scalar_tac
  · intro _
    rw [UScalar.val_and]
    exact Nat.and_lt_two_pow _ (by omega)

/-- **`get`**: an `n`-bit value; the position moves forward by exactly `n`. -/
@[step]
theorem get.spec (input : Slice Std.U8) (pos : Std.Usize) (n : Std.U32) :
    get input pos n ⦃ (r : core.result.Result (Std.U32 × Std.Usize) Error) =>
      match r with
      | .Ok (v, q) => q.val = pos.val + n.val ∧ q.val ≤ input.length * 8 ∧
          (n.val < 32 → v.val < 2^n.val)
      | .Err _ => True ⦄ := by
  unfold get
  step* by agrind
  have e := ok_of_branch cf_post ‹_›
  simp only [e] at r_post
  rw [i1_post, U32.cast_Usize_val_eq] at r_post
  exact ⟨r_post.1, r_post.2, v_post⟩

/-- **`align_to_byte`**: the next multiple of 8 at or after `pos`. -/
@[step]
theorem align_to_byte.spec (pos : Std.Usize) :
    align_to_byte pos ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok p => pos.val ≤ p.val ∧ p.val % 8 = 0 ∧ p.val < pos.val + 8
      | .Err _ => True ⦄ := by
  unfold align_to_byte
  step* by agrind
  have hr : r.val ≠ 0 := by intro h; apply ‹¬r = 0#usize›; scalar_tac
  simp only [‹o = _›] at o_post
  omega

end ldb_core.ldb_inflate.bits
