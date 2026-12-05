/-
Scalar, cast and shift lemmas used by the proofs of several crates. None of them
depends on a particular crate (crates are named only as examples).

* Casts: `Usize.cast_U64_val` (`usize as u64`), `U64.cast_Usize_val_or` (`u64 as usize`:
  equal, or the value did not fit), `cast_val_of_lt` (any non-truncating unsigned cast),
  `I8_cast_I64_val` (`i8 as i64`), `U8_hcast_I64_val` (`u8 as i64`), `u8_cast_usize_lt`
  (`(b as usize) < 256`). The library's widening lemmas are registered for `grind`/`agrind`
  below (they are only `simp`/`scalar_tac` lemmas there).
* Platform width: `usize_max_ge` (`usize::MAX ≥ 2^32 - 1`), `numBits_ge_32` (have it in the
  context before `step*` so shifts `1 << l` with `l < 32` are discharged), `one_shl_usize`.
* `u64`: `U64_size_eq` (`UScalar.size .U64 = 2^64`), `one_shl_u64`, `not_val` (`!x`),
  `wrap_add` (`wrapping_add` of a value and a sign-extended offset, as an `Int` sum).
* Bits: `shiftRight_lt_two_pow`, `and_two_pow_ne_zero` (testing bit `k`).

Lists and arrays are in `Proofs.Common.List`.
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

/-- `b as usize` for a `u8` is below 256 (the side condition of the library's
`Array.index_usize_spec` when `step*` has already split the cast off into a variable). -/
@[scalar_tac_simps, grind ., agrind .]
theorem u8_cast_usize_lt (b : Std.U8) : (UScalar.cast .Usize b).val < 256 := by
  rw [U8.cast_Usize_val_eq]; scalar_tac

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

/-- Bit `k` of a value below `2^(k+1)` is set iff the value is at least `2^k`. -/
theorem and_two_pow_ne_zero (b k : Nat) (hb : b < 2^(k+1)) :
    (b &&& 2^k ≠ 0) ↔ 2^k ≤ b := by
  rw [Nat.and_two_pow]
  have key : b.testBit k = true ↔ 2^k ≤ b := by
    constructor
    · exact Nat.ge_two_pow_of_testBit
    · intro h
      rw [Nat.testBit_eq_decide_div_mod_eq]
      have h2 : b / 2^k < 2 := by
        rw [Nat.div_lt_iff_lt_mul (Nat.two_pow_pos k)]
        rw [Nat.pow_succ] at hb; omega
      have h1 : 1 ≤ b / 2^k := (Nat.le_div_iff_mul_le (Nat.two_pow_pos k)).mpr (by simpa using h)
      have : b / 2^k = 1 := by omega
      simp [this]
  cases h : b.testBit k <;> simp_all

/-! ## `u64` -/

theorem U64_size_eq : UScalar.size .U64 = 2^64 := by simp [U64.size, U64.numBits]

/-- `1 << k` in `u64` for `k < 64`. -/
theorem one_shl_u64 (k : Nat) (h : k < 64) : 1 <<< k % U64.size = 2^k := by
  rw [Nat.one_shiftLeft, U64.size, U64.numBits]
  exact Nat.mod_eq_of_lt (Nat.pow_lt_pow_right (by decide) h)

/-- `!x` on a `u64`. -/
theorem not_val (x : Std.U64) : (~~~x).val = 2^64 - 1 - x.val := by
  have : (~~~x).val = (~~~x.bv).toNat := rfl
  rw [this, BitVec.toNat_not]; rfl

/-- `a.wrapping_add(r as u64)` for a sign-extended `r`: the sum taken modulo `2^64`
(`ldb-x86`'s relative branch targets). -/
theorem wrap_add (A : Nat) (r : Int) :
    (A % 2^64 + (r % 2^64).toNat) % 2^64 = ((A + r) % 2^64).toNat := by
  have h1 : 0 ≤ r % 2^64 := Int.emod_nonneg _ (by norm_num)
  have h2 : 0 ≤ ((A : Int) + r) % 2^64 := Int.emod_nonneg _ (by norm_num)
  zify
  rw [Int.toNat_of_nonneg h1, Int.toNat_of_nonneg h2]
  omega

end ldb_core
