/-
Shared lemmas for the proofs about `core/ldb-cfi` (namespace `ldb_core.ldb_cfi`): the
instances and `?` specification `step*` needs, the values of the constants of `consts.rs` and
`program.rs` (Aeneas makes them irreducible), the specs of the small helpers of `lib.rs`
(`add`, `to_usize`, `leb_error`, `uleb`, `sleb`), and two generic lemmas:

* `spec_self_eq`: strengthen a triple `m ⦃ p ⦄` to `m ⦃ r => m = ok r ∧ p r ⦄`, so that a
  postcondition can name the result of a call (used to state that `fde_at`/`find_fde` return
  what `entry_header`/`fde_at`/`contains` compute);
* `nonempty` instances for every error enum of the crate.
-/
import Proofs.LdbBytes.Read
import Proofs.LdbBytes.Leb128

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core

/-- A total-correctness triple also records the value it computes: `m = ok r`. -/
theorem spec_self_eq {α : Type} {m : Result α} {p : α → Prop} (h : m ⦃ p ⦄) :
    m ⦃ r => m = ok r ∧ p r ⦄ := by
  obtain ⟨x, hx, hp⟩ := exists_ok_of_spec h
  rw [hx]; simpa using hp

end ldb_core

namespace ldb_core.ldb_cfi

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

/-! ## Constants (Aeneas makes them irreducible) -/

@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_HIGH_MASK_val : consts.DW_CFA_HIGH_MASK.val = 192 := by
  simp [consts.DW_CFA_HIGH_MASK]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_LOW_MASK_val : consts.DW_CFA_LOW_MASK.val = 63 := by
  simp [consts.DW_CFA_LOW_MASK]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_ADVANCE_LOC_val : consts.DW_CFA_ADVANCE_LOC.val = 64 := by
  simp [consts.DW_CFA_ADVANCE_LOC]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_OFFSET_val : consts.DW_CFA_OFFSET.val = 128 := by
  simp [consts.DW_CFA_OFFSET]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_RESTORE_val : consts.DW_CFA_RESTORE.val = 192 := by
  simp [consts.DW_CFA_RESTORE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_ADVANCE_LOC1_val : consts.DW_CFA_ADVANCE_LOC1.val = 2 := by
  simp [consts.DW_CFA_ADVANCE_LOC1]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_ADVANCE_LOC2_val : consts.DW_CFA_ADVANCE_LOC2.val = 3 := by
  simp [consts.DW_CFA_ADVANCE_LOC2]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_ADVANCE_LOC4_val : consts.DW_CFA_ADVANCE_LOC4.val = 4 := by
  simp [consts.DW_CFA_ADVANCE_LOC4]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_OFFSET_EXTENDED_val : consts.DW_CFA_OFFSET_EXTENDED.val = 5 := by
  simp [consts.DW_CFA_OFFSET_EXTENDED]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_RESTORE_EXTENDED_val : consts.DW_CFA_RESTORE_EXTENDED.val = 6 := by
  simp [consts.DW_CFA_RESTORE_EXTENDED]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_UNDEFINED_val : consts.DW_CFA_UNDEFINED.val = 7 := by
  simp [consts.DW_CFA_UNDEFINED]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_SAME_VALUE_val : consts.DW_CFA_SAME_VALUE.val = 8 := by
  simp [consts.DW_CFA_SAME_VALUE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_REGISTER_val : consts.DW_CFA_REGISTER.val = 9 := by
  simp [consts.DW_CFA_REGISTER]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_REMEMBER_STATE_val : consts.DW_CFA_REMEMBER_STATE.val = 10 := by
  simp [consts.DW_CFA_REMEMBER_STATE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_RESTORE_STATE_val : consts.DW_CFA_RESTORE_STATE.val = 11 := by
  simp [consts.DW_CFA_RESTORE_STATE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_DEF_CFA_val : consts.DW_CFA_DEF_CFA.val = 12 := by
  simp [consts.DW_CFA_DEF_CFA]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_DEF_CFA_REGISTER_val : consts.DW_CFA_DEF_CFA_REGISTER.val = 13 := by
  simp [consts.DW_CFA_DEF_CFA_REGISTER]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_DEF_CFA_OFFSET_val : consts.DW_CFA_DEF_CFA_OFFSET.val = 14 := by
  simp [consts.DW_CFA_DEF_CFA_OFFSET]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_DEF_CFA_EXPRESSION_val : consts.DW_CFA_DEF_CFA_EXPRESSION.val = 15 := by
  simp [consts.DW_CFA_DEF_CFA_EXPRESSION]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_EXPRESSION_val : consts.DW_CFA_EXPRESSION.val = 16 := by
  simp [consts.DW_CFA_EXPRESSION]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_OFFSET_EXTENDED_SF_val : consts.DW_CFA_OFFSET_EXTENDED_SF.val = 17 := by
  simp [consts.DW_CFA_OFFSET_EXTENDED_SF]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_DEF_CFA_SF_val : consts.DW_CFA_DEF_CFA_SF.val = 18 := by
  simp [consts.DW_CFA_DEF_CFA_SF]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_DEF_CFA_OFFSET_SF_val : consts.DW_CFA_DEF_CFA_OFFSET_SF.val = 19 := by
  simp [consts.DW_CFA_DEF_CFA_OFFSET_SF]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_VAL_OFFSET_val : consts.DW_CFA_VAL_OFFSET.val = 20 := by
  simp [consts.DW_CFA_VAL_OFFSET]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_VAL_OFFSET_SF_val : consts.DW_CFA_VAL_OFFSET_SF.val = 21 := by
  simp [consts.DW_CFA_VAL_OFFSET_SF]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_VAL_EXPRESSION_val : consts.DW_CFA_VAL_EXPRESSION.val = 22 := by
  simp [consts.DW_CFA_VAL_EXPRESSION]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_MIPS_ADVANCE_LOC8_val : consts.DW_CFA_MIPS_ADVANCE_LOC8.val = 29 := by
  simp [consts.DW_CFA_MIPS_ADVANCE_LOC8]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_AARCH64_NEGATE_RA_STATE_WITH_PC_val : consts.DW_CFA_AARCH64_NEGATE_RA_STATE_WITH_PC.val = 44 := by
  simp [consts.DW_CFA_AARCH64_NEGATE_RA_STATE_WITH_PC]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_GNU_WINDOW_SAVE_val : consts.DW_CFA_GNU_WINDOW_SAVE.val = 45 := by
  simp [consts.DW_CFA_GNU_WINDOW_SAVE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_GNU_ARGS_SIZE_val : consts.DW_CFA_GNU_ARGS_SIZE.val = 46 := by
  simp [consts.DW_CFA_GNU_ARGS_SIZE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_CFA_GNU_NEGATIVE_OFFSET_EXTENDED_val : consts.DW_CFA_GNU_NEGATIVE_OFFSET_EXTENDED.val = 47 := by
  simp [consts.DW_CFA_GNU_NEGATIVE_OFFSET_EXTENDED]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_OMIT_val : consts.DW_EH_PE_OMIT.val = 255 := by
  simp [consts.DW_EH_PE_OMIT]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_FORMAT_MASK_val : consts.DW_EH_PE_FORMAT_MASK.val = 15 := by
  simp [consts.DW_EH_PE_FORMAT_MASK]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_APPLICATION_MASK_val : consts.DW_EH_PE_APPLICATION_MASK.val = 112 := by
  simp [consts.DW_EH_PE_APPLICATION_MASK]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_ABSPTR_val : consts.DW_EH_PE_ABSPTR.val = 0 := by
  simp [consts.DW_EH_PE_ABSPTR]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_ULEB128_val : consts.DW_EH_PE_ULEB128.val = 1 := by
  simp [consts.DW_EH_PE_ULEB128]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_UDATA2_val : consts.DW_EH_PE_UDATA2.val = 2 := by
  simp [consts.DW_EH_PE_UDATA2]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_UDATA4_val : consts.DW_EH_PE_UDATA4.val = 3 := by
  simp [consts.DW_EH_PE_UDATA4]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_UDATA8_val : consts.DW_EH_PE_UDATA8.val = 4 := by
  simp [consts.DW_EH_PE_UDATA8]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_SIGNED_val : consts.DW_EH_PE_SIGNED.val = 8 := by
  simp [consts.DW_EH_PE_SIGNED]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_SLEB128_val : consts.DW_EH_PE_SLEB128.val = 9 := by
  simp [consts.DW_EH_PE_SLEB128]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_SDATA2_val : consts.DW_EH_PE_SDATA2.val = 10 := by
  simp [consts.DW_EH_PE_SDATA2]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_SDATA4_val : consts.DW_EH_PE_SDATA4.val = 11 := by
  simp [consts.DW_EH_PE_SDATA4]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_SDATA8_val : consts.DW_EH_PE_SDATA8.val = 12 := by
  simp [consts.DW_EH_PE_SDATA8]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_PCREL_val : consts.DW_EH_PE_PCREL.val = 16 := by
  simp [consts.DW_EH_PE_PCREL]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_TEXTREL_val : consts.DW_EH_PE_TEXTREL.val = 32 := by
  simp [consts.DW_EH_PE_TEXTREL]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_DATAREL_val : consts.DW_EH_PE_DATAREL.val = 48 := by
  simp [consts.DW_EH_PE_DATAREL]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_FUNCREL_val : consts.DW_EH_PE_FUNCREL.val = 64 := by
  simp [consts.DW_EH_PE_FUNCREL]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_ALIGNED_val : consts.DW_EH_PE_ALIGNED.val = 80 := by
  simp [consts.DW_EH_PE_ALIGNED]
@[simp, scalar_tac_simps, grind =, agrind =] theorem consts.DW_EH_PE_INDIRECT_val : consts.DW_EH_PE_INDIRECT.val = 128 := by
  simp [consts.DW_EH_PE_INDIRECT]
@[simp, scalar_tac_simps, grind =, agrind =] theorem program.MAX_REGS_val : program.MAX_REGS.val = 128 := by
  simp [program.MAX_REGS]
@[simp, scalar_tac_simps, grind =, agrind =] theorem program.MAX_STACK_val : program.MAX_STACK.val = 8 := by
  simp [program.MAX_STACK]

/-! ## Helpers of `lib.rs` -/

@[step]
theorem add.spec (a b : Std.Usize) :
    add a b ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok x => x.val = a.val + b.val
      | .Err e => e = .Truncated ∧ Usize.max < a.val + b.val ⦄ := by
  unfold add
  step*

@[step]
theorem to_usize.spec (v : Std.U64) :
    to_usize v ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok x => x.val = v.val
      | .Err e => e = .ValueTooLarge ⦄ := by
  unfold to_usize
  step*

@[step]
theorem leb_error.spec (e : ldb_bytes.leb128.Error) :
    leb_error e ⦃ (e' : Error) => e' ≠ .NoProgress ⦄ := by
  unfold leb_error
  split <;> simp

/-- **`uleb`**: on success the offset moves forward and stays inside the buffer. -/
@[step]
theorem uleb.spec (buf : Slice Std.U8) (off : Std.Usize) :
    uleb buf off ⦃ (r : core.result.Result (Std.U64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => off.val < q.val ∧ q.val ≤ buf.length
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold uleb
  step*
  obtain ⟨_, _⟩ := x
  simp_all

@[step]
theorem sleb.spec (buf : Slice Std.U8) (off : Std.Usize) :
    sleb buf off ⦃ (r : core.result.Result (Std.I64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => off.val < q.val ∧ q.val ≤ buf.length
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold sleb
  step*
  obtain ⟨_, _⟩ := x
  simp_all

end ldb_core.ldb_cfi

/-- Close a goal left by `step_auto`/`resolve_branches` in this crate's proofs: try, in order,
nothing, `simp`, arithmetic, `simp_all` (+ arithmetic), and splitting every `Result`. -/
macro "cfi_finish" : tactic =>
  `(tactic| first
    | done
    | (simp at *; done)
    | scalar_tac
    | (simp_all; done)
    | (simp_all <;> scalar_tac)
    | ((repeat' case_result) <;> simp_all <;> scalar_tac))
