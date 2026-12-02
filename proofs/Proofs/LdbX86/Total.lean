/-
L1 for `ldb-x86`, stated plainly: every function returns `ok` on every input, i.e. it does not
panic, overflow, index out of bounds or diverge. Corollaries of the `@[step]` specifications in
`Proofs/LdbX86/*.lean`, which also carry the postconditions; `AxiomCheck/LdbX86.lean` checks
all of them. `Usize` is not fixed to 64 bits in the Aeneas model, so these hold on 32-bit
hosts too.

The main results beyond totality:
* `decode_bounds`, `decode.decode_fields_inside`: on `Ok x`, `1 ≤ x.len ≤ 15`,
  `offset + x.len ≤ bytes.len()`, and opcode, ModRM, SIB, displacement and immediate lie inside
  `[offset, offset + x.len)` (positions in `Insn` are relative to `offset`);
* `decode.decode_window`, `decode.decode_eq_decode_window`: the result of
  `decode bytes offset` depends only on `bytes[offset .. offset + 15]` (which of those bytes
  exist, and their values);
* `flow_direct_target`: for `Jump`, `CondJump`, `Call`, `Loop`, `XBegin` the target is
  `flow.relTarget x addr` = `addr + len + sign-extended displacement` modulo 2^64, then modulo
  2^16 when `66` without `REX.W` makes the operand size 16.
-/
import Proofs.LdbX86.Window
import Proofs.LdbX86.Derived

open Aeneas Aeneas.Std Result

namespace ldb_core.ldb_x86

/-! ## Main results -/

/-- **`decode`**: total; on `Ok x`, `1 ≤ x.len ≤ 15`, the instruction lies inside `bytes`, and
its fields are laid out as `decode.Wf` says. -/
theorem decode_bounds (bytes : Slice Std.U8) (offset : Std.Usize) :
    ∃ r, decode.decode bytes offset = ok r ∧
      ∀ x, r = .Ok x → 1 ≤ x.len.val ∧ x.len.val ≤ 15 ∧
        offset.val + x.len.val ≤ bytes.length ∧ decode.Wf x := by
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec (decode.decode.spec bytes offset)
  exact ⟨r, hr, by rintro x rfl; exact hp⟩

/-- **Direct branch targets**: whenever `flow` classifies an instruction as a direct relative
branch, the target is `relTarget x addr`. -/
theorem flow_direct_target (x : Insn) (addr t : Std.U64)
    (h : flow.flow x addr = ok (.Jump t) ∨ flow.flow x addr = ok (.CondJump t) ∨
      flow.flow x addr = ok (.Call t) ∨ flow.flow x addr = ok (.Loop t) ∨
      flow.flow x addr = ok (.XBegin t)) :
    t.val = flow.relTarget x addr := by
  obtain ⟨f, hf, hp⟩ := exists_ok_of_spec (flow.flow.spec x addr)
  rcases h with h | h | h | h | h <;> rw [hf] at h <;> simp at h <;> subst h <;> exact hp

/-! ## L1, `decode.rs` -/

namespace decode
theorem byte_at_total (code : Slice Std.U8) (i : Std.Usize) : Total (byte_at code i) :=
  total_of_spec (byte_at.spec code i)
theorem legacy_pp_total (p : Prefixes) : Total (legacy_pp p) :=
  total_of_spec (legacy_pp.spec p)
theorem start_total (p : Prefixes) (e : Encoding) (map opcode : Std.U8) (pos : Std.Usize) : Total (start p e map opcode pos) :=
  total_of_spec (start.spec p e map opcode pos)
theorem is_legacy_total (x : Insn) (map : Std.U8) : Total (is_legacy x map) :=
  total_of_spec (is_legacy.spec x map)
theorem mod_ignored_total (x : Insn) : Total (mod_ignored x) :=
  total_of_spec (mod_ignored.spec x)
theorem modrm_ok_total (x : Insn) : Total (modrm_ok x) :=
  total_of_spec (modrm_ok.spec x)
theorem adjust_imm_total (x : Insn) (kind : Std.U8) : Total (adjust_imm x kind) :=
  total_of_spec (adjust_imm.spec x kind)
theorem imm_bytes_total (x : Insn) (kind : Std.U8) : Total (imm_bytes x kind) :=
  total_of_spec (imm_bytes.spec x kind)
theorem vex_prefixes_ok_total (p : Prefixes) : Total (vex_prefixes_ok p) :=
  total_of_spec (vex_prefixes_ok.spec p)
theorem vex_entry_total (map op : Std.U8) (evex : Bool) : Total (vex_entry map op evex) :=
  total_of_spec (vex_entry.spec map op evex)
theorem apx_entry_total (op : Std.U8) : Total (apx_entry op) :=
  total_of_spec (apx_entry.spec op)
theorem is_3dnow_total (s : Std.U8) : Total (is_3dnow s) :=
  total_of_spec (is_3dnow.spec s)
theorem scan_prefixes_total (code : Slice Std.U8) : Total (scan_prefixes code) :=
  total_of_spec (scan_prefixes.spec code)
theorem le_total (code : Slice Std.U8) (pos n : Std.Usize) : Total (le code pos n) :=
  total_of_spec (le.spec code pos n)
theorem addressing_total (code : Slice Std.U8) (x : Insn) (pos : Std.Usize) : Total (addressing code x pos) :=
  total_of_spec (addressing.spec code x pos)
theorem finish_total (code : Slice Std.U8) (insn : Insn) (entry : Std.U8) : Total (finish code insn entry) :=
  total_of_spec (finish.spec code insn entry)
theorem two_byte_total (code : Slice Std.U8) (p : Prefixes) : Total (two_byte code p) :=
  total_of_spec (two_byte.spec code p)
theorem vex_total (code : Slice Std.U8) (p : Prefixes) (b : Std.U8) : Total (vex code p b) :=
  total_of_spec (vex.spec code p b)
theorem xop_total (code : Slice Std.U8) (p : Prefixes) : Total (xop code p) :=
  total_of_spec (xop.spec code p)
theorem evex_total (code : Slice Std.U8) (p : Prefixes) : Total (evex code p) :=
  total_of_spec (evex.spec code p)
theorem rex2_total (code : Slice Std.U8) (p : Prefixes) : Total (rex2 code p) :=
  total_of_spec (rex2.spec code p)
theorem after_prefixes_total (code : Slice Std.U8) (p : Prefixes) : Total (after_prefixes code p) :=
  total_of_spec (after_prefixes.spec code p)
theorem decode_total (bytes : Slice Std.U8) (offset : Std.Usize) : Total (decode bytes offset) :=
  total_of_spec (decode.spec bytes offset)
end decode

/-! ## L1, `flow.rs` -/

namespace flow
theorem is_legacy_total (x : Insn) (map : Std.U8) : Total (is_legacy x map) :=
  total_of_spec (is_legacy.spec x map)
theorem next_address_total (x : Insn) (addr : Std.U64) : Total (next_address x addr) :=
  total_of_spec (next_address.spec x addr)
theorem short_branch_total (x : Insn) : Total (short_branch x) :=
  total_of_spec (short_branch.spec x)
theorem relative_target_total (x : Insn) (addr : Std.U64) : Total (relative_target x addr) :=
  total_of_spec (relative_target.spec x addr)
theorem has_memory_operand_total (x : Insn) : Total (has_memory_operand x) :=
  total_of_spec (has_memory_operand.spec x)
theorem is_vsib_total (x : Insn) : Total (is_vsib x) :=
  total_of_spec (is_vsib.spec x)
theorem memory_operand_unchecked_total (x : Insn) (addr : Std.U64) : Total (memory_operand_unchecked x addr) :=
  total_of_spec (memory_operand_unchecked.spec x addr)
theorem memory_operand_total (x : Insn) (addr : Std.U64) : Total (memory_operand x addr) :=
  total_of_spec (memory_operand.spec x addr)
theorem rm_operand_total (x : Insn) (addr : Std.U64) : Total (rm_operand x addr) :=
  total_of_spec (rm_operand.spec x addr)
theorem flow_0f_total (x : Insn) (addr : Std.U64) : Total (flow_0f x addr) :=
  total_of_spec (flow_0f.spec x addr)
theorem flow_one_byte_total (x : Insn) (addr : Std.U64) : Total (flow_one_byte x addr) :=
  total_of_spec (flow_one_byte.spec x addr)
theorem flow_total (x : Insn) (addr : Std.U64) : Total (flow x addr) :=
  total_of_spec (flow.spec x addr)
theorem writes_rsp_total (x : Insn) : Total (writes_rsp x) :=
  total_of_spec (writes_rsp.spec x)
theorem is_rep_string_total (x : Insn) : Total (is_rep_string x) :=
  total_of_spec (is_rep_string.spec x)
theorem is_endbr64_total (x : Insn) : Total (is_endbr64 x) :=
  total_of_spec (is_endbr64.spec x)
theorem is_endbr32_total (x : Insn) : Total (is_endbr32 x) :=
  total_of_spec (is_endbr32.spec x)
theorem is_nop_total (x : Insn) : Total (is_nop x) :=
  total_of_spec (is_nop.spec x)
theorem access_code_total (c : Std.U8) : Total (access_code c) :=
  total_of_spec (access_code.spec c)
theorem mem_access_total (x : Insn) : Total (mem_access x) :=
  total_of_spec (mem_access.spec x)
end flow

/-! ## L1, derived impls and accessors (`lib.rs`) -/

theorem Error_CoreCloneClone_clone_total (e : Error) : Total (Error.Insts.CoreCloneClone.clone e) :=
  total_of_spec (Error.Insts.CoreCloneClone.clone.spec e)
theorem Error_CoreCmpPartialEqError_eq_total (a b : Error) : Total (Error.Insts.CoreCmpPartialEqError.eq a b) :=
  total_of_spec (Error.Insts.CoreCmpPartialEqError.eq.spec a b)
theorem Error_CoreConvertFromError_from_total (e : ldb_bytes.read.Error) : Total (Error.Insts.CoreConvertFromError.from e) :=
  total_of_spec (Error.Insts.CoreConvertFromError.from.spec e)
theorem Encoding_CoreCloneClone_clone_total (e : Encoding) : Total (Encoding.Insts.CoreCloneClone.clone e) :=
  total_of_spec (Encoding.Insts.CoreCloneClone.clone.spec e)
theorem Encoding_CoreCmpPartialEqEncoding_eq_total (a b : Encoding) : Total (Encoding.Insts.CoreCmpPartialEqEncoding.eq a b) :=
  total_of_spec (Encoding.Insts.CoreCmpPartialEqEncoding.eq.spec a b)
theorem Insn_CoreCloneClone_clone_total (x : Insn) : Total (Insn.Insts.CoreCloneClone.clone x) :=
  total_of_spec (Insn.Insts.CoreCloneClone.clone.spec x)
theorem Insn_CoreCmpPartialEqInsn_eq_total (x y : Insn) : Total (Insn.Insts.CoreCmpPartialEqInsn.eq x y) :=
  total_of_spec (Insn.Insts.CoreCmpPartialEqInsn.eq.spec x y)
theorem Insn_modrm_mod_total (x : Insn) : Total (Insn.modrm_mod x) :=
  total_of_spec (Insn.modrm_mod.spec x)
theorem Insn_modrm_reg_total (x : Insn) : Total (Insn.modrm_reg x) :=
  total_of_spec (Insn.modrm_reg.spec x)
theorem Insn_modrm_rm_total (x : Insn) : Total (Insn.modrm_rm x) :=
  total_of_spec (Insn.modrm_rm.spec x)
theorem decode_Prefixes_CoreCloneClone_clone_total (p : decode.Prefixes) : Total (decode.Prefixes.Insts.CoreCloneClone.clone p) :=
  total_of_spec (decode.Prefixes.Insts.CoreCloneClone.clone.spec p)
theorem decode_Prefixes_CoreCmpPartialEqPrefixes_eq_total (p q : decode.Prefixes) : Total (decode.Prefixes.Insts.CoreCmpPartialEqPrefixes.eq p q) :=
  total_of_spec (decode.Prefixes.Insts.CoreCmpPartialEqPrefixes.eq.spec p q)
theorem flow_MemOperand_CoreCloneClone_clone_total (m : flow.MemOperand) : Total (flow.MemOperand.Insts.CoreCloneClone.clone m) :=
  total_of_spec (flow.MemOperand.Insts.CoreCloneClone.clone.spec m)
theorem flow_MemOperand_CoreCmpPartialEqMemOperand_eq_total (m n : flow.MemOperand) : Total (flow.MemOperand.Insts.CoreCmpPartialEqMemOperand.eq m n) :=
  total_of_spec (flow.MemOperand.Insts.CoreCmpPartialEqMemOperand.eq.spec m n)
theorem flow_Operand_CoreCloneClone_clone_total (o : flow.Operand) : Total (flow.Operand.Insts.CoreCloneClone.clone o) :=
  total_of_spec (flow.Operand.Insts.CoreCloneClone.clone.spec o)
theorem flow_Operand_CoreCmpPartialEqOperand_eq_total (o p : flow.Operand) : Total (flow.Operand.Insts.CoreCmpPartialEqOperand.eq o p) :=
  total_of_spec (flow.Operand.Insts.CoreCmpPartialEqOperand.eq.spec o p)
theorem flow_Flow_CoreCloneClone_clone_total (f : flow.Flow) : Total (flow.Flow.Insts.CoreCloneClone.clone f) :=
  total_of_spec (flow.Flow.Insts.CoreCloneClone.clone.spec f)
theorem flow_Flow_CoreCmpPartialEqFlow_eq_total (f g : flow.Flow) : Total (flow.Flow.Insts.CoreCmpPartialEqFlow.eq f g) :=
  total_of_spec (flow.Flow.Insts.CoreCmpPartialEqFlow.eq.spec f g)
theorem flow_MemAccess_CoreCloneClone_clone_total (m : flow.MemAccess) : Total (flow.MemAccess.Insts.CoreCloneClone.clone m) :=
  total_of_spec (flow.MemAccess.Insts.CoreCloneClone.clone.spec m)
theorem flow_MemAccess_CoreCmpPartialEqMemAccess_eq_total (m n : flow.MemAccess) : Total (flow.MemAccess.Insts.CoreCmpPartialEqMemAccess.eq m n) :=
  total_of_spec (flow.MemAccess.Insts.CoreCmpPartialEqMemAccess.eq.spec m n)

end ldb_core.ldb_x86
