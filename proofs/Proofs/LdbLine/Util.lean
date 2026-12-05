/-
Shared lemmas for the proofs about `core/ldb-line` (namespace `ldb_core.ldb_line`):
the instances and `?` specifications `step*` needs, `NotNoProgress`, and the values of the
constants of `consts.rs`. The tactics (`step_auto`, `finish_results`, …), `LoopPost`/`loop_spec`
and the LEB128 `@[step]` lemmas come from `Proofs.Common` and `Proofs.LdbBytes.Leb128`.
-/
import Generated.LdbLine
import Proofs.LdbBytes.Read
import Proofs.LdbBytes.Leb128

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_line

/-- A result that is not `Err NoProgress`. -/
def NotNoProgress {T : Type} : core.result.Result T Error → Prop
  | .Ok _ => True
  | .Err e => e ≠ .NoProgress

@[simp] theorem NotNoProgress_ok {T : Type} (x : T) : NotNoProgress (.Ok x : core.result.Result T Error) := trivial
@[simp] theorem NotNoProgress_err {T : Type} (e : Error) :
    NotNoProgress (.Err e : core.result.Result T Error) ↔ e ≠ .NoProgress := Iff.rfl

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

/-! ## Constants of `consts.rs` (Aeneas makes them irreducible) -/

namespace consts
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_COPY_val : DW_LNS_COPY.val = 1 := by
  simp [DW_LNS_COPY]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_ADVANCE_PC_val :
    DW_LNS_ADVANCE_PC.val = 2 := by simp [DW_LNS_ADVANCE_PC]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_ADVANCE_LINE_val :
    DW_LNS_ADVANCE_LINE.val = 3 := by simp [DW_LNS_ADVANCE_LINE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_SET_FILE_val :
    DW_LNS_SET_FILE.val = 4 := by simp [DW_LNS_SET_FILE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_SET_COLUMN_val :
    DW_LNS_SET_COLUMN.val = 5 := by simp [DW_LNS_SET_COLUMN]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_NEGATE_STMT_val :
    DW_LNS_NEGATE_STMT.val = 6 := by simp [DW_LNS_NEGATE_STMT]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_SET_BASIC_BLOCK_val :
    DW_LNS_SET_BASIC_BLOCK.val = 7 := by simp [DW_LNS_SET_BASIC_BLOCK]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_CONST_ADD_PC_val :
    DW_LNS_CONST_ADD_PC.val = 8 := by simp [DW_LNS_CONST_ADD_PC]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_FIXED_ADVANCE_PC_val :
    DW_LNS_FIXED_ADVANCE_PC.val = 9 := by simp [DW_LNS_FIXED_ADVANCE_PC]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_SET_PROLOGUE_END_val :
    DW_LNS_SET_PROLOGUE_END.val = 10 := by simp [DW_LNS_SET_PROLOGUE_END]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_SET_EPILOGUE_BEGIN_val :
    DW_LNS_SET_EPILOGUE_BEGIN.val = 11 := by simp [DW_LNS_SET_EPILOGUE_BEGIN]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNS_SET_ISA_val :
    DW_LNS_SET_ISA.val = 12 := by simp [DW_LNS_SET_ISA]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNE_END_SEQUENCE_val :
    DW_LNE_END_SEQUENCE.val = 1 := by simp [DW_LNE_END_SEQUENCE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNE_SET_ADDRESS_val :
    DW_LNE_SET_ADDRESS.val = 2 := by simp [DW_LNE_SET_ADDRESS]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNE_DEFINE_FILE_val :
    DW_LNE_DEFINE_FILE.val = 3 := by simp [DW_LNE_DEFINE_FILE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LNE_SET_DISCRIMINATOR_val :
    DW_LNE_SET_DISCRIMINATOR.val = 4 := by simp [DW_LNE_SET_DISCRIMINATOR]
end consts

end ldb_core.ldb_line
