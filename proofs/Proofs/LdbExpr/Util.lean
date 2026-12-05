/-
Shared lemmas for the proofs about `core/ldb-expr` (namespace `ldb_core.ldb_expr`): the
instances and `?` specification `step*` needs, and the values of the constants the code does
arithmetic with (Aeneas makes constants `@[irreducible]`).
-/
import Generated.LdbExpr
import Proofs.LdbBytes.Read
import Proofs.LdbBytes.Leb128

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_expr

instance : Nonempty Error := ⟨.Truncated⟩

/-- A result that is not `Err OutOfFuel` (only `eval::run` produces that error). -/
def NoFuel {T : Type} : core.result.Result T Error → Prop
  | .Ok _ => True
  | .Err e => e ≠ .OutOfFuel

@[simp] theorem NoFuel_ok {T : Type} (x : T) : NoFuel (.Ok x : core.result.Result T Error) :=
  trivial
@[simp] theorem NoFuel_err {T : Type} (e : Error) :
    NoFuel (.Err e : core.result.Result T Error) ↔ e ≠ .OutOfFuel := Iff.rfl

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

namespace consts
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_OP_lit0_val : DW_OP_lit0.val = 48 := by
  simp [DW_OP_lit0]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_OP_lit31_val : DW_OP_lit31.val = 79 := by
  simp [DW_OP_lit31]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_OP_reg0_val : DW_OP_reg0.val = 80 := by
  simp [DW_OP_reg0]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_OP_reg31_val : DW_OP_reg31.val = 111 := by
  simp [DW_OP_reg31]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_OP_breg0_val : DW_OP_breg0.val = 112 := by
  simp [DW_OP_breg0]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_OP_breg31_val :
    DW_OP_breg31.val = 143 := by
  simp [DW_OP_breg31]
end consts

namespace eval
@[simp, scalar_tac_simps, grind =, agrind =] theorem STACK_SIZE_val : STACK_SIZE.val = 64 := by
  simp [STACK_SIZE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem CALL_DEPTH_val : CALL_DEPTH.val = 8 := by
  simp [CALL_DEPTH]
end eval

end ldb_core.ldb_expr
