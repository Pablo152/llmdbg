/-
Scalar, cast, shift and list lemmas used by the proofs of several crates. None of them
mentions a particular crate.

* Casts: `Usize.cast_U64_val` (`usize as u64`), `U64.cast_Usize_val_or` (`u64 as usize`:
  equal, or the value did not fit), `cast_val_of_lt` (any non-truncating unsigned cast),
  `I8_cast_I64_val` (`i8 as i64`), `U8_hcast_I64_val` (`u8 as i64`). The library's widening
  lemmas are registered for `grind`/`agrind` below (they are only `simp`/`scalar_tac`
  lemmas there).
* Platform width: `usize_max_ge` (`usize::MAX ≥ 2^32 - 1`), `numBits_ge_32` (have it in the
  context before `step*` so shifts `1 << l` with `l < 32` are discharged), `one_shl_usize`.
* Bits: `shiftRight_lt_two_pow`.
* Lists and arrays: `list_getElem!_set`, `list_getElem_eq_getElem!` (convert the `l[i]`
  that `Array.index_usize`/`Slice.index_usize` give into `l[i]!`), `array_repeat_getElem!`.
-/
import Proofs.Common.Basic

open Aeneas Aeneas.Std Result

namespace ldb_core

/-! ## Casts -/

-- Integer widenings, for `agrind` (they are `simp`/`scalar_tac` lemmas in the library).
attribute [grind =, agrind =] U8.cast_Usize_val_eq U8.cast_U64_val_eq U16.cast_U64_val_eq
  U32.cast_U64_val_eq

/-- `x as u64` for a `usize` (no model lemma in the library). -/
@[simp, scalar_tac_simps, grind =, agrind =]
theorem Usize.cast_U64_val (x : Std.Usize) : (UScalar.cast .U64 x).val = x.val := by
  rw [UScalar.cast_val_eq]
  simp only [UScalarTy.U64_numBits_eq]
  have := usize_max_lt_two_pow_64
  exact Nat.mod_eq_of_lt (by scalar_tac)

/-- `x as usize` for a `u64`: the same value unless it does not fit. -/
@[grind ., agrind .]
theorem U64.cast_Usize_val_or (x : Std.U64) :
    (UScalar.cast .Usize x).val = x.val ∨ Usize.max < x.val := by
  by_cases h : x.val ≤ Usize.max
  · exact Or.inl (U64.cast_Usize_val_of_le x h)
  · exact Or.inr (by omega)

/-- A cast that does not truncate keeps the value (any source and target width). -/
theorem cast_val_of_lt {src : UScalarTy} (tgt : UScalarTy) (x : UScalar src)
    (h : x.val < 2^tgt.numBits) : (UScalar.cast tgt x).val = x.val := by
  rw [UScalar.cast_val_eq]; exact Nat.mod_eq_of_lt h

/-- `x as i64` for an `i8` (sign extension keeps the value). -/
theorem I8_cast_I64_val (x : Std.I8) : (IScalar.cast .I64 x).val = x.val :=
  IScalar.val_mod_pow_greater_numBits _ x (by simp)

/-- `x as i64` for a `u8` (`UScalar.hcast_val_eq` gives a `bmod`). -/
theorem U8_hcast_I64_val (x : Std.U8) : (UScalar.hcast .I64 x).val = x.val := by
  rw [UScalar.hcast_val_eq]
  have : x.val < 256 := by scalar_tac
  apply Int.bmod_eq_of_le <;> simp <;> omega

/-! ## Platform width and shifts -/

/-- `usize` has at least 32 bits (`scalar_tac` does not know it). -/
theorem usize_max_ge : 2^32 - 1 ≤ Usize.max := by
  rcases Usize.bounds_eq with h | h <;> rw [h] <;> simp [U32.max_eq, U64.max_eq]

theorem numBits_ge_32 : 32 ≤ System.Platform.numBits := by
  rcases System.Platform.numBits_eq with h | h <;> omega

/-- `1 << x` in `usize` for `x < 32`. -/
theorem one_shl_usize (x : Nat) (h : x < 32) : 1 <<< x % Usize.size = 2^x := by
  rw [Nat.one_shiftLeft]
  apply Nat.mod_eq_of_lt
  rw [Usize.size]
  exact lt_of_lt_of_le (Nat.pow_lt_pow_right (by decide) h)
    (Nat.pow_le_pow_right (by decide) (by simp [Usize.numBits]))

theorem shiftRight_lt_two_pow (x l r : Nat) (hx : x < 2^l) (hr : r ≤ l) :
    x >>> r < 2^(l - r) := by
  rw [Nat.shiftRight_eq_div_pow, Nat.div_lt_iff_lt_mul (Nat.two_pow_pos r), ← Nat.pow_add,
    Nat.sub_add_cancel hr]
  exact hx

/-! ## Lists and arrays -/

theorem list_getElem!_set {α : Type} [Inhabited α] (l : List α) (i j : Nat) (x : α)
    (hi : i < l.length) : (l.set i x)[j]! = if i = j then x else l[j]! := by
  by_cases h : i = j
  · subst h; simp [hi]
  · simp [h, List.getElem!_eq_getElem?_getD]

theorem list_getElem_eq_getElem! {α : Type} [Inhabited α] (l : List α) (i : Nat)
    (hi : i < l.length) : l[i] = l[i]! := (getElem!_pos l i hi).symm

theorem array_repeat_getElem! {α : Type} [Inhabited α] (n : Usize) (x : α) (j : Nat)
    (hj : j < n.val) : (Array.repeat n x).val[j]! = x := by
  simp [Array.repeat, hj]

end ldb_core
