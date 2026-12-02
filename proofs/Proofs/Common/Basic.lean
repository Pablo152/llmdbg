/-
Generic lemmas about the Aeneas model of Rust's `?` operator and of a few scalar
operations, shared by every proof file about the core crates (part of `Proofs.Common`).

* `from_residual_FromSame_spec`: `?` on a `Result` whose error type is unchanged needs no
  `From` side condition (the library's `from_residual.spec` asks for one, which `step*`
  cannot discharge on its own).
* `ok_of_branch`/`err_of_branch`: recover the `Result` a `?` was applied to from the
  `ControlFlow` branch `step*` split on.
* `or_shl_eq_add`: OR-ing disjoint shifted bytes is addition (for little-endian reads).
* `exists_ok_of_spec`: a total-correctness triple stated without the WP notation.

Nothing here mentions a particular crate.
-/
import Generated.LdbCore

open Aeneas Aeneas.Std Result

namespace ldb_core

@[simp, grind =, agrind =]
theorem FromSame_from {T : Type} (x : T) : (core.convert.FromSame T).from x = ok x := rfl

/-- `let x ← if c then a else b; f x`: Aeneas translates a Rust `let x = if … { … } else { … };`
this way, and `step*` does not go through a bind whose left side is an `if`. Rewrite with this
lemma (and `Std.bind_ok`) before `step*`. -/
theorem ite_bind {α β : Type} (c : Prop) [Decidable c] (a b : Result α) (f : α → Result β) :
    Std.bind (if c then a else b) f = (if c then Std.bind a f else Std.bind b f) := by
  split <;> rfl

/-- `?` propagating an error of the same type. -/
@[step]
theorem from_residual_FromSame_spec (T : Type) {E : Type} (r : core.result.Result Never E) :
    core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual T
      (core.convert.FromSame E) r
    ⦃ (out : core.result.Result T E) => ∃ e, r = .Err e ∧ out = .Err e ⦄ := by
  match r with
  | .Ok x => cases x
  | .Err e => simp [core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]

theorem ok_of_branch {T E : Type} {r : core.result.Result T E}
    {cf : core.ops.control_flow.ControlFlow (core.result.Result Never E) T} {v : T}
    (hp : match r with
      | .Ok v => cf = .Continue v
      | .Err e => cf = .Break (.Err e))
    (h : cf = .Continue v) : r = .Ok v := by
  cases r <;> simp_all

theorem err_of_branch {T E : Type} {r : core.result.Result T E}
    {cf : core.ops.control_flow.ControlFlow (core.result.Result Never E) T}
    {res : core.result.Result Never E}
    (hp : match r with
      | .Ok v => cf = .Continue v
      | .Err e => cf = .Break (.Err e))
    (h : cf = .Break res) : ∃ e, r = .Err e ∧ res = .Err e := by
  cases r <;> simp_all

/-- OR-ing a value below `2^k` with another shifted left by `k` (in an `n`-bit type, without
loss) adds them. -/
theorem or_shl_eq_add (a b k n : Nat) (ha : a < 2^k) (hb : 2^k * b < 2^n) :
    a ||| (b <<< k) % 2^n = a + 2^k * b := by
  rw [Nat.shiftLeft_eq, Nat.mul_comm, Nat.mod_eq_of_lt hb, Nat.or_comm,
    ← Nat.two_pow_add_eq_or_of_lt ha, Nat.add_comm]

theorem usize_max_lt_two_pow_64 : Usize.max < 2^64 := by
  rcases Usize.bounds_eq with h | h <;> rw [h] <;> simp [U32.max_eq, U64.max_eq]

theorem two_pow_usize_bits : 2^UScalarTy.Usize.numBits = Usize.max + 1 := by
  rcases System.Platform.numBits_eq with h | h <;>
    simp [Usize.max, Usize.numBits, h]

/-- `v as usize` for a `u64` that fits. -/
theorem U64.cast_Usize_val_of_le (v : Std.U64) (h : v.val ≤ Usize.max) :
    (UScalar.cast .Usize v).val = v.val := by
  rw [UScalar.cast_val_eq, two_pow_usize_bits]
  exact Nat.mod_eq_of_lt (Nat.lt_succ_of_le h)

/-- `usize::MAX as u64`. -/
theorem Usize.MAX_cast_U64_val : (UScalar.cast .U64 core.num.Usize.MAX).val = Usize.max := by
  rw [UScalar.cast_val_eq]
  simp only [core.num.Usize.MAX, UScalar.ofNatCore_val_eq, UScalarTy.U64_numBits_eq]
  exact Nat.mod_eq_of_lt usize_max_lt_two_pow_64

/-- A window `l[a..a+n]` is a contiguous sub-list of `l`. -/
theorem take_drop_infix {α : Type} (l : List α) (a n : Nat) : (l.drop a).take n <:+: l :=
  ((List.take_prefix n (l.drop a)).isInfix).trans (List.drop_suffix a l).isInfix

/-- A total-correctness triple, stated without the WP notation: the computation returns
`ok` (no panic, overflow, out-of-bounds access or divergence) and the result satisfies `p`. -/
theorem exists_ok_of_spec {α : Type} {m : Result α} {p : α → Prop} (h : m ⦃ p ⦄) :
    ∃ x, m = ok x ∧ p x := by
  cases m using Result.cases with
  | ret x => exact ⟨x, rfl, by simpa using h⟩
  | vis e k => simp at h
  | div => simp at h

end ldb_core
