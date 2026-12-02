/-
Proofs about `core/ldb-x86/src/flow.rs` (namespace `ldb_core.ldb_x86.flow`).

L1: every function is total (a `@[step]` triple with no precondition), for every `Insn`,
whether or not it came from `decode`.

Direct branch targets (`flow_direct_target`): for `Jump`, `CondJump`, `Call`, `Loop` and
`XBegin` the target is `relTarget x addr`, the next instruction's address `addr + len` plus the
sign-extended displacement (the immediate's low 1, 2 or 4 bytes as `imm_size` says), modulo
2^64, and truncated to 16 bits when `66` without `REX.W` makes the operand size 16.
-/
import Proofs.LdbX86.Decode

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_x86.flow

/-! ## The target of a relative branch -/

theorem wrap_add (A : Nat) (r : Int) :
    (A % 2^64 + (r % 2^64).toNat) % 2^64 = ((A + r) % 2^64).toNat := by
  have h1 : 0 ≤ r % 2^64 := Int.emod_nonneg _ (by norm_num)
  have h2 : 0 ≤ ((A : Int) + r) % 2^64 := Int.emod_nonneg _ (by norm_num)
  zify
  rw [Int.toNat_of_nonneg h1, Int.toNat_of_nonneg h2]
  omega


/-- The displacement of a relative branch: the low `imm_size` bytes of the immediate (1, 2,
else 4), as a signed number. -/
def relDisp (x : Insn) : Int :=
  if x.imm_size.val = 1 then Int.bmod (x.imm.val % 2^8 : Nat) (2^8)
  else if x.imm_size.val = 2 then Int.bmod (x.imm.val % 2^16 : Nat) (2^16)
  else Int.bmod (x.imm.val % 2^32 : Nat) (2^32)

/-- The target of a relative branch at `addr`: `addr + len + disp` modulo 2^64, then modulo
2^16 for operand size 16 (`66` without `REX.W`). -/
def relTarget (x : Insn) (addr : Std.U64) : Nat :=
  if x.opsize = true ∧ x.w = false then
    (((addr.val + x.len.val : Nat) + relDisp x) % 2^64).toNat % 2^16
  else
    (((addr.val + x.len.val : Nat) + relDisp x) % 2^64).toNat

@[step]
theorem is_legacy.spec (x : Insn) (map : Std.U8) : is_legacy x map ⦃ (r : Bool) =>
    (r = true ↔ ((x.encoding = .Legacy ∨ x.encoding = .Rex2) ∧ x.map = map)) ⦄ := by
  unfold is_legacy
  step*

/-- **`next_address`**: `addr + len` modulo 2^64. -/
@[step]
theorem next_address.spec (x : Insn) (addr : Std.U64) :
    next_address x addr ⦃ (a : Std.U64) => a.val = (addr.val + x.len.val) % 2^64 ⦄ := by
  unfold next_address
  step*
  simp [*, U64.size, U64.numBits]

@[step]
theorem short_branch.spec (x : Insn) :
    short_branch x ⦃ (b : Bool) => (b = true ↔ (x.opsize = true ∧ x.w = false)) ⦄ := by
  unfold short_branch
  step*
  all_goals simp_all

/-- The displacement as computed by `relative_target`. -/
theorem disp_val (x : Insn) :
    (if x.imm_size = 1#usize then
        IScalar.cast IScalarTy.I64 (UScalar.hcast IScalarTy.I8 (UScalar.cast UScalarTy.U8 x.imm))
      else if x.imm_size = 2#usize then
        IScalar.cast IScalarTy.I64 (UScalar.hcast IScalarTy.I16 (UScalar.cast UScalarTy.U16 x.imm))
      else IScalar.cast IScalarTy.I64
        (UScalar.hcast IScalarTy.I32 (UScalar.cast UScalarTy.U32 x.imm))).val = relDisp x := by
  unfold relDisp
  split_ifs with h1 h2 h3 h4 h5 h6 <;> simp_all [UScalar.cast_val_eq] <;> scalar_tac

/-- **`relative_target`**: the branch target `relTarget x addr`. -/
@[step]
theorem relative_target.spec (x : Insn) (addr : Std.U64) :
    relative_target x addr ⦃ (t : Std.U64) => t.val = relTarget x addr ⦄ := by
  unfold relative_target next_address short_branch
  simp only [lift, Std.bind_ok, ite_ok]
  simp only [WP.spec_ok]
  have hw := wrap_add (addr.val + x.len.val) (relDisp x)
  have hs : UScalar.size UScalarTy.U64 = 2^64 := by simp [U64.size, U64.numBits]
  have hm : (65535#u64).val = 2^16 - 1 := by simp
  by_cases hb : (if x.opsize = true then decide ¬x.w = true else false) = true
  · have hc : x.opsize = true ∧ x.w = false := by
      revert hb; cases x.opsize <;> cases x.w <;> simp
    rw [if_pos hb, UScalar.val_and, hm, Nat.and_two_pow_sub_one_eq_mod,
      core.num.U64.wrapping_add_val_eq, core.num.U64.wrapping_add_val_eq, IScalar.hcast_val_eq,
      disp_val, Usize.cast_U64_val, hs, UScalarTy.U64_numBits_eq, relTarget, if_pos hc, hw]
  · have hc : ¬(x.opsize = true ∧ x.w = false) := by
      revert hb; cases x.opsize <;> cases x.w <;> simp
    rw [if_neg hb,
      core.num.U64.wrapping_add_val_eq, core.num.U64.wrapping_add_val_eq, IScalar.hcast_val_eq,
      disp_val, Usize.cast_U64_val, hs, UScalarTy.U64_numBits_eq, relTarget, if_neg hc, hw]


/-! ## Memory operands -/

@[step]
theorem has_memory_operand.spec (x : Insn) : has_memory_operand x ⦃ _ => True ⦄ := by
  unfold has_memory_operand
  step*

@[step]
theorem is_vsib.spec (x : Insn) : is_vsib x ⦃ _ => True ⦄ := by
  unfold is_vsib
  step*

@[step]
theorem memory_operand_unchecked.spec (x : Insn) (addr : Std.U64) :
    memory_operand_unchecked x addr ⦃ _ => True ⦄ := by
  unfold memory_operand_unchecked
  simp only [ite_ok, Std.bind_ok]
  step_fast

@[step]
theorem memory_operand.spec (x : Insn) (addr : Std.U64) :
    memory_operand x addr ⦃ _ => True ⦄ := by
  unfold memory_operand
  step*

@[step]
theorem rm_operand.spec (x : Insn) (addr : Std.U64) : rm_operand x addr ⦃ _ => True ⦄ := by
  unfold rm_operand
  step*

/-! ## Control flow -/

/-- Postcondition of the classifiers: the target of every direct relative branch is
`relTarget x addr`. -/
def FlowPost (x : Insn) (addr : Std.U64) : Flow → Prop
  | .Jump t => t.val = relTarget x addr
  | .CondJump t => t.val = relTarget x addr
  | .Call t => t.val = relTarget x addr
  | .Loop t => t.val = relTarget x addr
  | .XBegin t => t.val = relTarget x addr
  | _ => True

/-- Closes a leaf `ok f ⦃ FlowPost x addr ⦄` left by `step_split`. -/
macro "flow_close" : tactic => `(tactic| first
  | (simp only [WP.spec_ok, FlowPost]; done)
  | (simp only [WP.spec_ok, FlowPost]; assumption)
  | assumption)

@[step]
theorem flow_0f.spec (x : Insn) (addr : Std.U64) : flow_0f x addr ⦃ FlowPost x addr ⦄ := by
  unfold flow_0f
  step_split
  all_goals flow_close

@[step]
theorem flow_one_byte.spec (x : Insn) (addr : Std.U64) :
    flow_one_byte x addr ⦃ FlowPost x addr ⦄ := by
  unfold flow_one_byte
  step_split
  all_goals flow_close

/-- **`flow`** (L1 and the branch targets): total for every instruction and address; for
`Jump`, `CondJump`, `Call`, `Loop` and `XBegin` the target is `relTarget x addr`. -/
@[step]
theorem flow.spec (x : Insn) (addr : Std.U64) : flow x addr ⦃ FlowPost x addr ⦄ := by
  unfold flow
  step_split
  all_goals flow_close

/-! ## Flags and memory access -/

@[step]
theorem writes_rsp.spec (x : Insn) : writes_rsp x ⦃ _ => True ⦄ := by
  unfold writes_rsp
  step_split

@[step]
theorem is_rep_string.spec (x : Insn) : is_rep_string x ⦃ _ => True ⦄ := by
  unfold is_rep_string
  step*

@[step]
theorem is_endbr64.spec (x : Insn) : is_endbr64 x ⦃ _ => True ⦄ := by
  unfold is_endbr64
  step*

@[step]
theorem is_endbr32.spec (x : Insn) : is_endbr32 x ⦃ _ => True ⦄ := by
  unfold is_endbr32
  step*

@[step]
theorem is_nop.spec (x : Insn) : is_nop x ⦃ _ => True ⦄ := by
  unfold is_nop
  step*

@[step]
theorem access_code.spec (c : Std.U8) : access_code c ⦃ _ => True ⦄ := by
  unfold access_code
  split <;> simp

/-- **`mem_access`** (L1): total; the table lookup `ONE_BYTE_ACCESS[opcode]` is in bounds by
`table_index_u8`. -/
@[step]
theorem mem_access.spec (x : Insn) : mem_access x ⦃ _ => True ⦄ := by
  unfold mem_access
  step_split

end ldb_core.ldb_x86.flow
