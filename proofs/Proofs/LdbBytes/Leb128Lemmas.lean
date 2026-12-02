/-
Arithmetic and list facts used by the LEB128 proofs in `Leb128.lean`.

These are ordinary lemmas about `Nat`, `Int` and `List`; nothing here is trusted.
-/
import Proofs.LdbBytes.Leb128Spec

open Aeneas Aeneas.Std

namespace ldb_core.ldb_bytes.leb128.Spec

/-! ## Unsigned -/

theorem U64_size_eq : U64.size = 2^64 := by simp [U64.size, U64.numBits]

theorem encodeU_of_lt {w : Nat} (h : w < 128) : encodeU w = [mkByte w] := by
  rw [encodeU]; simp [h]

theorem encodeU_of_ge {w : Nat} (h : 128 ≤ w) :
    encodeU w = mkByte (w % 128 + 128) :: encodeU (w / 128) := by
  rw [encodeU]; simp [Nat.not_lt.mpr h]

theorem encodeU_length_pos (w : Nat) : 0 < (encodeU w).length := by
  rw [encodeU]; split <;> simp

theorem encodeU_length_le (k : Nat) : ∀ w, w < 128^(k+1) → (encodeU w).length ≤ k + 1 := by
  induction k with
  | zero => intro w h; simp at h; simp [encodeU_of_lt h]
  | succ k ih =>
    intro w h
    by_cases hw : w < 128
    · simp [encodeU_of_lt hw]
    · rw [encodeU_of_ge (by omega)]
      have : w / 128 < 128^(k+1) := by
        rw [Nat.div_lt_iff_lt_mul (by decide)]; rw [pow_succ] at h; exact h
      simpa using ih _ this

theorem encodeU_length_le_ten {w : Nat} (h : w < 2^64) : (encodeU w).length ≤ 10 :=
  encodeU_length_le 9 w (by omega)

@[simp] theorem and_127 (b : Nat) : b &&& 127 = b % 128 :=
  Nat.and_two_pow_sub_one_eq_mod b 7

theorem lt_128_and_128 : ∀ b < 128, b &&& 128 = 0 := by decide +kernel

theorem byte_or_128 : ∀ b < 128, b ||| 128 = b + 128 := by decide +kernel

/-- One step of the unsigned decoder: OR-ing the next seven-bit group into the
accumulated low bits. -/
theorem acc_step (v s : Nat) (hv : v < 2^64) :
    v % 2^s ||| ((v / 2^s % 128) <<< s) % 2^64 = v % 2^(s+7) := by
  have hm : v % 2^(s+7) = v % 2^s + 2^s * (v / 2^s % 128) := by
    rw [pow_add, Nat.mod_mul]; rfl
  have hle : v % 2^(s+7) ≤ v := Nat.mod_le _ _
  have hlow : v % 2^s < 2^s := Nat.mod_lt _ (by positivity)
  have hfit : v / 2^s % 128 * 2^s < 2^64 := by
    rw [Nat.mul_comm]; omega
  rw [Nat.shiftLeft_eq, Nat.mod_eq_of_lt hfit, hm, Nat.add_comm, Nat.mul_comm,
    Nat.two_pow_add_eq_or_of_lt hlow, Nat.or_comm, Nat.mul_comm]

theorem acc_done (v s : Nat) (hv : v < 2^64) (hw : v / 2^s < 128) :
    v % 2^s ||| ((v / 2^s % 128) <<< s) % 2^64 = v := by
  rw [acc_step v s hv]
  apply Nat.mod_eq_of_lt
  rw [Nat.div_lt_iff_lt_mul (by positivity)] at hw
  rw [pow_add]; omega

theorem getElem_of_drop_eq_cons {α} {l : List α} {n : Nat} {a : α} {t : List α}
    (h : l.drop n = a :: t) : ∃ hn : n < l.length, l[n] = a := by
  have hn : n < l.length := by
    have := congrArg List.length h; simp at this; omega
  refine ⟨hn, ?_⟩
  have := congrArg (fun l => l[0]?) h
  simp [List.getElem?_drop] at this
  simpa [List.getElem?_eq_getElem hn] using this

theorem drop_succ_of_drop_eq_cons {α} {l : List α} {n : Nat} {a : α} {t : List α}
    (h : l.drop n = a :: t) : l.drop (n+1) = t := by
  rw [← List.drop_drop, h]; rfl

/-! ## Signed -/

theorem encodeS_of_small {w : Int} (h : -64 ≤ w ∧ w < 64) : encodeS w = [mkByte (w % 128).toNat] := by
  rw [encodeS]; simp [h]

theorem encodeS_of_big {w : Int} (h : ¬(-64 ≤ w ∧ w < 64)) :
    encodeS w = mkByte ((w % 128).toNat + 128) :: encodeS (w / 128) := by
  rw [encodeS]; simp only [h, ite_false]

theorem encodeS_length_pos (w : Int) : 0 < (encodeS w).length := by
  rw [encodeS]; split <;> simp

theorem encodeS_length_le (k : Nat) : ∀ w : Int, -64 * 128^k ≤ w → w < 64 * 128^k →
    (encodeS w).length ≤ k + 1 := by
  induction k with
  | zero => intro w h1 h2; simp at h1 h2; simp [encodeS_of_small ⟨h1, h2⟩]
  | succ k ih =>
    intro w h1 h2
    by_cases hw : -64 ≤ w ∧ w < 64
    · simp [encodeS_of_small hw]
    · rw [encodeS_of_big hw]
      have e : (128 : Int)^(k+1) = 128^k * 128 := pow_succ _ _
      have hp : (0 : Int) < 128^k := by positivity
      have := ih (w / 128) (by rw [Int.le_ediv_iff_mul_le (by decide)]; rw [e] at h1; linarith)
        (by rw [Int.ediv_lt_iff_lt_mul (by decide)]; rw [e] at h2; linarith)
      simp; omega

theorem encodeS_length_le_ten {w : Int} (h1 : -2^63 ≤ w) (h2 : w < 2^63) :
    (encodeS w).length ≤ 10 :=
  encodeS_length_le 9 w (by norm_num at *; omega) (by norm_num at *; omega)

/-- `v mod a·128` splits into the low part and the next seven-bit group. -/
theorem int_emod_mul_128 (v a : Int) (ha : 0 < a) :
    v % (a * 128) = v % a + a * (v / a % 128) := by
  have h1 := Int.emod_add_mul_ediv v a
  have h2 := Int.emod_add_mul_ediv (v / a) 128
  have r0 := Int.emod_nonneg v (Int.ne_of_gt ha)
  have r1 := Int.emod_lt_of_pos v ha
  have l0 := Int.emod_nonneg (v / a) (show (128 : Int) ≠ 0 by decide)
  have l1 := Int.emod_lt_of_pos (v / a) (show (0 : Int) < 128 by decide)
  have hv : v = (v % a + a * (v / a % 128)) + (a * 128) * (v / a / 128) := by
    calc v = v % a + a * (v / a) := h1.symm
      _ = v % a + a * (v / a % 128 + 128 * (v / a / 128)) := by rw [h2]
      _ = _ := by ring
  have hb1 : 0 ≤ a * (v / a % 128) := Int.mul_nonneg (Int.le_of_lt ha) l0
  have hb2 : a * (v / a % 128) ≤ a * 127 := Int.mul_le_mul_of_nonneg_left (by omega) (Int.le_of_lt ha)
  conv => lhs; rw [hv]
  rw [Int.add_mul_emod_self_left, Int.emod_eq_of_lt (by omega) (by omega)]


theorem pow_two_pos_int (s : Nat) : (0 : Int) < 2^s := by positivity

theorem toNat_two_pow (s : Nat) : ((2 : Int)^s).toNat = 2^s := by
  rw [show (2 : Int)^s = ((2^s : Nat) : Int) by push_cast; rfl, Int.toNat_natCast]

/-- One step of the signed decoder below bit 63. -/
theorem accS (v : Int) (s : Nat) (hs : s ≤ 56) :
    (v % 2^s).toNat ||| ((((v / 2^s) % 128).toNat <<< s) % 2^64) = (v % 2^(s+7)).toNat := by
  have ha := pow_two_pos_int s
  have hsplit := int_emod_mul_128 v (2^s) ha
  rw [show (2 : Int)^s * 128 = 2^(s+7) by rw [pow_add]; norm_num] at hsplit
  have r0 := Int.emod_nonneg v (Int.ne_of_gt ha)
  have r1 := Int.emod_lt_of_pos v ha
  have l0 := Int.emod_nonneg (v / 2^s) (show (128 : Int) ≠ 0 by decide)
  have l1 := Int.emod_lt_of_pos (v / 2^s) (show (0 : Int) < 128 by decide)
  set r := v % 2^s
  set l := v / 2^s % 128
  have hr : r.toNat < 2^s := by
    have := toNat_two_pow s
    omega
  have hl : l.toNat < 128 := by omega
  have hfit : l.toNat * 2^s < 2^64 := by
    have : 2^s * 128 ≤ 2^64 := by
      rw [show (128 : Nat) = 2^7 from rfl, ← pow_add]; exact Nat.pow_le_pow_right (by decide) (by omega)
    nlinarith
  rw [Nat.shiftLeft_eq, Nat.mod_eq_of_lt hfit, Nat.or_comm, Nat.mul_comm,
    ← Nat.two_pow_add_eq_or_of_lt hr, hsplit]
  have hmul : (2^s * l).toNat = 2^s * l.toNat := by
    rw [Int.toNat_mul (by positivity) l0, toNat_two_pow]
  rw [Int.toNat_add r0 (Int.mul_nonneg (Int.le_of_lt ha) l0), hmul]; ring

theorem accS63 (v : Int) (h1 : -2^63 ≤ v) (h2 : v < 2^63) :
    (v % 2^63).toNat ||| ((((v / 2^63) % 128).toNat <<< 63) % 2^64) = (v % 2^64).toNat := by
  have e1 : ((v % 2^63).toNat : Int) = v % 2^63 := Int.toNat_of_nonneg (Int.emod_nonneg _ (by norm_num))
  have e2 : ((v % 2^64).toNat : Int) = v % 2^64 := Int.toNat_of_nonneg (Int.emod_nonneg _ (by norm_num))
  have hr : (v % 2^63).toNat < 2^63 := by norm_num at *; omega
  by_cases hneg : v < 0
  · have hw : v / 2^63 = -1 := by norm_num at *; omega
    rw [hw, Nat.or_comm]
    rw [show ((-1 : Int) % 128).toNat <<< 63 % 2^64 = 2^63 * 1 by norm_num [Nat.shiftLeft_eq]]
    rw [← Nat.two_pow_add_eq_or_of_lt hr]
    norm_num at *; omega
  · have hw : v / 2^63 = 0 := by norm_num at *; omega
    rw [hw]
    norm_num at *; omega


theorem small_and_64 : ∀ b < 64, b &&& 64 = 0 := by decide +kernel
theorem big_and_64 : ∀ b, 64 ≤ b → b < 128 → b &&& 64 ≠ 0 := by decide +kernel

/-- `u64::MAX << t`, the sign-extension mask. -/
theorem max_shl_mod (t : Nat) (ht : t ≤ 64) :
    ((2^64 - 1) <<< t) % 2^64 = 2^t * (2^(64-t) - 1) := by
  have hAB : 2^64 = 2^t * 2^(64-t) := by rw [← pow_add]; congr 1; omega
  have hA : 1 ≤ 2^t := Nat.one_le_two_pow
  have hB : 1 ≤ 2^(64-t) := Nat.one_le_two_pow
  rw [Nat.shiftLeft_eq, hAB]
  generalize 2^t = A at *
  generalize 2^(64-t) = B at *
  have h1 : 1 ≤ A * B := Nat.one_le_iff_ne_zero.mpr (by positivity)
  have h2 : A ≤ A * B := Nat.le_mul_of_pos_right A hB
  have e : (A * B - 1) * A = A * (B - 1) + A * B * (A - 1) := by
    zify [h1, hA, hB]; ring
  rw [e, Nat.add_mul_mod_self_left, Nat.mod_eq_of_lt]
  have : A * (B - 1) = A * B - A := by rw [Nat.mul_sub_one]
  omega

theorem finS_nonneg (v : Int) (s : Nat) (hv : v < 2^63) (hw1 : 0 ≤ v / 2^s) (hw2 : v / 2^s < 64) :
    ((v / 2^s) % 128).toNat &&& 64 = 0 ∧
    Int.bmod ((v % 2^(s+7)).toNat : Int) (2^64) = v := by
  have ha := pow_two_pos_int s
  have hv0 : 0 ≤ v := by
    by_contra h
    have : v / 2^s < 0 := Int.ediv_neg_of_neg_of_pos (by omega) ha
    omega
  have hvlt : v < 2^s * 64 := by
    rw [Int.ediv_lt_iff_lt_mul ha] at hw2; linarith
  constructor
  · apply small_and_64; omega
  · have : v % 2^(s+7) = v := by
      apply Int.emod_eq_of_lt hv0
      rw [pow_add]; linarith
    rw [this, Int.toNat_of_nonneg hv0]
    apply Int.bmod_eq_of_le_mul_two <;> norm_num at * <;> omega

theorem finS_neg (v : Int) (s : Nat) (hs : s ≤ 56) (hv : -2^63 ≤ v)
    (hw1 : -64 ≤ v / 2^s) (hw2 : v / 2^s < 0) :
    ((v / 2^s) % 128).toNat &&& 64 ≠ 0 ∧
    Int.bmod (((v % 2^(s+7)).toNat ||| ((2^64 - 1) <<< (s+7)) % 2^64 : Nat) : Int) (2^64) = v := by
  have ha := pow_two_pos_int s
  have hvneg : v < 0 := by
    by_contra h
    have : 0 ≤ v / 2^s := Int.ediv_nonneg (by omega) (Int.le_of_lt ha)
    omega
  have hvge : -64 * 2^s ≤ v := by
    rw [Int.le_ediv_iff_mul_le ha] at hw1; linarith
  constructor
  · apply big_and_64 <;> omega
  · have e7 : (2 : Int)^(s+7) = 2^s * 128 := by rw [pow_add]; norm_num
    have hr : v % 2^(s+7) = v + 2^(s+7) := by
      have h := Int.emod_eq_of_lt (a := v + 2^(s+7)) (b := 2^(s+7)) (by omega) (by omega)
      rwa [Int.add_emod_right] at h
    have hR : ((v + 2^(s+7)).toNat : Int) = v + 2^(s+7) := Int.toNat_of_nonneg (by omega)
    have hRlt : (v + 2^(s+7)).toNat < 2^(s+7) := by
      have := toNat_two_pow (s+7); omega
    rw [hr, max_shl_mod (s+7) (by omega), Nat.or_comm, ← Nat.two_pow_add_eq_or_of_lt hRlt]
    have hB : 1 ≤ 2^(64-(s+7)) := Nat.one_le_two_pow
    have hAB : (2 : Int)^(s+7) * 2^(64-(s+7)) = 2^64 := by rw [← pow_add]; congr 1; omega
    have key : ((2^(s+7) * (2^(64-(s+7)) - 1) + (v + 2^(s+7)).toNat : Nat) : Int) = v + 2^64 := by
      rw [Nat.cast_add, Nat.cast_mul, Nat.cast_sub hB, hR, Nat.cast_pow, Nat.cast_pow, Nat.cast_one,
        Nat.cast_ofNat, Int.mul_sub, hAB]
      ring
    rw [key, Int.bmod_def]
    norm_num at *
    split <;> omega

theorem finS63 (v : Int) (h1 : -2^63 ≤ v) (h2 : v < 2^63) :
    Int.bmod ((v % 2^64).toNat : Int) (2^64) = v := by
  rw [Int.toNat_of_nonneg (Int.emod_nonneg _ (by norm_num)), Int.bmod_def]
  norm_num at *
  split <;> omega

theorem low63 (v : Int) (h1 : -2^63 ≤ v) (h2 : v < 2^63) :
    (v / 2^63 % 128).toNat = 0 ∨ (v / 2^63 % 128).toNat = 127 := by
  norm_num at *; omega

theorem I64_and_127 (x : Std.I64) : (x &&& 127#i64).val = x.val % 128 := by
  simp only [IScalar.val, IScalar.bv_and]
  rw [BitVec.toInt_eq_toNat_bmod, BitVec.toInt_eq_toNat_bmod, BitVec.toNat_and]
  simp
  have : x.bv.toNat < 2^64 := x.bv.isLt
  rw [Int.bmod_def, Int.bmod_def]
  norm_num at *
  split <;> split <;> omega

end ldb_core.ldb_bytes.leb128.Spec
