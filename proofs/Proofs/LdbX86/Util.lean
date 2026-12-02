/-
Shared lemmas for the proofs about `core/ldb-x86` (namespace `ldb_core.ldb_x86`): the
instances and `?` specification `step*` needs, the values of the constants (Aeneas makes them
irreducible), and the table lookup lemma.

* `table_index_u8`: indexing a 256-entry array with a `u8` widened to `usize` (`T[b as usize]`,
  the shape of every lookup in the opcode tables) never goes out of bounds. Generic: it is
  stated for any array of length 256 and any element type, and is a `@[step]` lemma for the
  composite `Array.index_usize a (UScalar.cast .Usize b)`.
* `u8_cast_usize_lt`: `(b as usize) < 256`, for the side condition of the library's
  `Array.index_usize_spec` when `step*` has already split the cast off into a variable.
-/
import Proofs.LdbBytes.Read

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core

/-! ## Table lookups (generic) -/

/-- `b as usize` for a `u8` is below 256. -/
@[scalar_tac_simps, grind ., agrind .]
theorem u8_cast_usize_lt (b : Std.U8) : (UScalar.cast .Usize b).val < 256 := by
  rw [U8.cast_Usize_val_eq]; scalar_tac

/-- **Table lookup with a byte**: `T[b as usize]` on a 256-entry array is in bounds, for any
array and any byte, and returns the `b`-th entry. -/
@[step]
theorem table_index_u8 {α : Type} [Inhabited α] (a : Array α 256#usize) (b : Std.U8) :
    Array.index_usize a (UScalar.cast .Usize b) ⦃ v => v = a.val[b.val]! ⦄ := by
  have hb : (UScalar.cast .Usize b).val < a.length := by
    simp only [Array.length, U8.cast_Usize_val_eq]; scalar_tac
  apply WP.spec_mono (Array.index_usize_spec a _ hb)
  intro v hv
  rw [hv, list_getElem_eq_getElem! _ _ (by simpa using hb), U8.cast_Usize_val_eq]

/-- The same, with the index already bound to a variable `i = b as usize`. -/
theorem table_index_of_eq {α : Type} [Inhabited α] (a : Array α 256#usize) (i : Std.Usize)
    (b : Std.U8) (h : i.val = b.val) :
    Array.index_usize a i ⦃ v => v = a.val[b.val]! ⦄ := by
  have hb : i.val < a.length := by simp only [Array.length]; scalar_tac
  apply WP.spec_mono (Array.index_usize_spec a _ hb)
  intro v hv
  rw [hv, list_getElem_eq_getElem! _ _ (by simpa using hb), h]

end ldb_core

namespace ldb_core.ldb_x86

instance : Nonempty Error := ⟨.Truncated⟩

/-- `?` on an `ldb_bytes::read::Error` (the `From` impl maps every error to `Truncated`). -/
@[step]
theorem from_residual_read_spec (T : Type) (r : core.result.Result Never ldb_bytes.read.Error) :
    core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual T
      Error.Insts.CoreConvertFromError r
    ⦃ (out : core.result.Result T Error) => out = .Err .Truncated ⦄ := by
  match r with
  | .Ok x => cases x
  | .Err e =>
    simp [core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual,
      Error.Insts.CoreConvertFromError.from]

/-- Derived `PartialEq` of `Encoding` (used by `is_legacy`): equality of the variants. -/
@[step]
theorem Encoding.Insts.CoreCmpPartialEqEncoding.eq.spec (a b : Encoding) :
    Encoding.Insts.CoreCmpPartialEqEncoding.eq a b ⦃ (r : Bool) => (r = true ↔ a = b) ⦄ := by
  unfold Encoding.Insts.CoreCmpPartialEqEncoding.eq
  cases a <;> cases b <;> simp [Encoding.read_discriminant]

/-! ## Constants -/

@[simp, scalar_tac_simps, grind =, agrind =]
theorem decode.MAX_LEN_val : decode.MAX_LEN.val = 15 := by simp [decode.MAX_LEN]

namespace tables
@[simp, scalar_tac_simps, grind =, agrind =] theorem E_MODRM_val : E_MODRM = 1#u8 := by
  simp [E_MODRM]
@[simp, scalar_tac_simps, grind =, agrind =] theorem E_INVALID_val : E_INVALID = 16#u8 := by
  simp [E_INVALID]
@[simp, scalar_tac_simps, grind =, agrind =] theorem E_SPECIAL_val : E_SPECIAL = 32#u8 := by
  simp [E_SPECIAL]
@[simp, scalar_tac_simps, grind =, agrind =] theorem IMM_NONE_val : IMM_NONE = 0#u8 := by
  simp [IMM_NONE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem IMM_B_val : IMM_B = 1#u8 := by
  simp [IMM_B]
@[simp, scalar_tac_simps, grind =, agrind =] theorem IMM_W_val : IMM_W = 2#u8 := by
  simp [IMM_W]
@[simp, scalar_tac_simps, grind =, agrind =] theorem IMM_Z_val : IMM_Z = 3#u8 := by
  simp [IMM_Z]
end tables

@[simp, scalar_tac_simps, grind =, agrind =]
theorem flow.NO_REG_val : flow.NO_REG = 255#u8 := by simp [flow.NO_REG]

end ldb_core.ldb_x86

/-- `step_auto` with `step*`'s own side-condition solver instead of `agrind`: much faster on
the decoder's functions, whose side conditions are small offsets (`p.len + 3 ≤ usize::MAX`
with `p.len < 15`) but whose contexts are large (`agrind` spent most of the time in
e-matching over the bit-vector facts of the field computations). -/
macro "step_fast" : tactic =>
  `(tactic| ((step*); all_goals (repeat' (first
    | (case_pair; (try dsimp only); step*)
    | (case_pair; simp; step*)
    | (simp only [ldb_core.ite_bind, Aeneas.Std.bind_ok, Aeneas.Std.bind_assoc];
       step*)))))

/-- `let x ← if c then ok a else ok b` (a Rust `let x = if c { a } else { b };` with plain
values): rewriting with this and `bind_ok` before `step*` keeps the value as an `if` term
instead of splitting the proof in two at every such `let` (`ite_bind` does that: seven of them
in `evex` gave 128 paths and a timeout). -/
theorem ldb_core.ite_ok {α : Type} (c : Prop) [Decidable c] (a b : α) :
    (if c then ok a else ok b : Result α) = ok (if c then a else b) := by
  split <;> rfl

/-- For functions that are a tree of `if`s and `match`es on byte literals (opcode tables written
as code): step through binds and split the branches, one at a time, until every leaf is `ok`.
`step*` alone stops at (or times out on) a `match` with many `u8` literal arms. Leaves whose
postcondition is not `True` are left open. -/
macro "step_split" : tactic =>
  `(tactic| repeat' (first
    | (simp only [Aeneas.Std.WP.spec_ok]; done)
    | step
    | split))
