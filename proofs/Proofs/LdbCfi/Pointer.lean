/-
Proofs about `core/ldb-cfi/src/pointer.rs` (namespace `ldb_core.ldb_cfi.pointer`): encoded
pointers (`DW_EH_PE_*`).

L1: every function is total. Beyond that, every reader reports how far it moved:
`read_value`/`read_address`/`read_encoded_value` return an offset strictly past the input and
inside the buffer; `read_encoded` does too unless the encoding is `omit` (then nothing is
read and the offset is unchanged). `format_size` returns at most 255.
-/
import Proofs.LdbCfi.Util

set_option linter.unreachableTactic false
set_option linter.unusedTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_cfi.pointer

@[step]
theorem format_size.spec (format address_size : Std.U8) :
    format_size format address_size ⦃ (o : Option Std.Usize) =>
      ∀ s, o = some s → s.val ≤ 255 ⦄ := by
  unfold format_size
  step*
  all_goals finish_auto

@[step]
theorem encoding_valid.spec (enc : Std.U8) :
    encoding_valid enc ⦃ (_ : Bool) => True ⦄ := by
  unfold encoding_valid
  step*

/-- An offset strictly past `off` and inside `buf`. -/
def Past (buf : Slice Std.U8) (off : Std.Usize) {T : Type} :
    core.result.Result (T × Std.Usize) Error → Prop
  | .Ok (_, q) => off.val < q.val ∧ q.val ≤ buf.length
  | .Err _ => True

@[simp] theorem Past_ok {T : Type} (buf : Slice Std.U8) (off : Std.Usize) (x : T)
    (q : Std.Usize) : Past buf off (.Ok (x, q)) ↔ off.val < q.val ∧ q.val ≤ buf.length :=
  Iff.rfl
@[simp] theorem Past_err {T : Type} (buf : Slice Std.U8) (off : Std.Usize) (e : Error) :
    Past buf off (.Err e : core.result.Result (T × Std.Usize) Error) := trivial

@[step]
theorem read_address.spec (buf : Slice Std.U8) (off : Std.Usize) (address_size : Std.U8) :
    read_address buf off address_size ⦃ Past buf off ⦄ := by
  unfold read_address
  step_auto
  all_goals (try simp only [Past] at *)
  all_goals (try resolve_branches)
  all_goals finish_auto

@[step]
theorem read_value.spec (buf : Slice Std.U8) (off : Std.Usize) (format address_size : Std.U8) :
    read_value buf off format address_size ⦃ Past buf off ⦄ := by
  unfold read_value
  step_auto
  all_goals (try simp only [Past] at *)
  all_goals (try resolve_branches)
  all_goals finish_auto

@[step]
theorem align_padding.spec (addr : Std.U64) (size : Std.U8) :
    align_padding addr size ⦃ (r : Std.Usize) => r.val < 256 ⦄ := by
  unfold align_padding
  step*
  have hs : s.val < 256 := by rw [s_post, U8.cast_U64_val_eq]; scalar_tac
  have hb : 2^8 ≤ 2^UScalarTy.Usize.numBits :=
    Nat.pow_le_pow_right (by decide) (by have := numBits_ge_32; simp [UScalarTy.numBits] <;> omega)
  rw [cast_val_of_lt _ _ (by omega)]
  omega

@[step]
theorem value_start.spec (off : Std.Usize) (app : Std.U8) (ctx : PointerContext) :
    value_start off app ctx ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok p => off.val ≤ p.val
      | .Err _ => True ⦄ := by
  unfold value_start
  step_auto
  all_goals finish_auto

@[step]
theorem application_base.spec (app : Std.U8) (p : Std.Usize) (ctx : PointerContext) :
    application_base app p ctx ⦃ (_ : core.result.Result Std.U64 Error) => True ⦄ := by
  unfold application_base
  step*
  all_goals finish_auto

/-- Postcondition of `read_encoded`: `omit` reads nothing; anything else reads at least one
byte inside the buffer. -/
def EncodedPost (buf : Slice Std.U8) (off : Std.Usize) :
    core.result.Result (Pointer × Std.Usize) Error → Prop
  | .Ok (p, q) => (p = .Omitted ∧ q = off) ∨ (p ≠ .Omitted ∧ off.val < q.val ∧ q.val ≤ buf.length)
  | .Err _ => True

@[step]
theorem read_encoded.spec (buf : Slice Std.U8) (off : Std.Usize) (enc : Std.U8)
    (ctx : PointerContext) :
    read_encoded buf off enc ctx ⦃ EncodedPost buf off ⦄ := by
  unfold read_encoded
  step_auto
  all_goals (try simp only [EncodedPost, Past] at *)
  all_goals (try resolve_branches)
  all_goals finish_auto

@[step]
theorem read_encoded_value.spec (buf : Slice Std.U8) (off : Std.Usize) (enc : Std.U8)
    (ctx : PointerContext) :
    read_encoded_value buf off enc ctx ⦃ Past buf off ⦄ := by
  unfold read_encoded_value
  step_auto
  all_goals (try simp only [EncodedPost, Past] at *)
  all_goals (try resolve_branches)
  all_goals finish_auto

end ldb_core.ldb_cfi.pointer
