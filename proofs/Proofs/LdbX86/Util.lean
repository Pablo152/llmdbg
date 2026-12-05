/-
Shared lemmas for the proofs about `core/ldb-x86` (namespace `ldb_core.ldb_x86`): the
instances and `?` specification `step*` needs, and the values of the constants (Aeneas makes
them irreducible). The generic lemmas and tactics first written for this crate (the table
lookup `table_index_u8`, `u8_cast_usize_lt`, `ite_ok`, `wrap_add`, `step_fast`, `step_split`)
are in `Proofs/Common/`.
-/
import Generated.LdbX86
import Proofs.LdbBytes.Read

open Aeneas Aeneas.Std Result ControlFlow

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
