/-
Axiom check for `ldb-x86` (run by `lake build`, so by `scripts/check.sh`): every theorem
listed, and every declaration of the proof modules under `Proofs.LdbX86`, depends only on
`propext`, `Classical.choice` and `Quot.sound`; otherwise this file fails to build.
-/
import AxiomCheck.Tool
import Proofs.LdbX86.Total

-- Proofs/LdbX86/Util.lean
#assert_standard_axioms
  ldb_core.u8_cast_usize_lt
  ldb_core.table_index_u8
  ldb_core.table_index_of_eq
  ldb_core.ldb_x86.from_residual_read_spec
  ldb_core.ldb_x86.Encoding.Insts.CoreCmpPartialEqEncoding.eq.spec
  ldb_core.ldb_x86.decode.MAX_LEN_val
  ldb_core.ldb_x86.tables.E_MODRM_val
  ldb_core.ldb_x86.tables.E_INVALID_val
  ldb_core.ldb_x86.tables.E_SPECIAL_val
  ldb_core.ldb_x86.tables.IMM_NONE_val
  ldb_core.ldb_x86.tables.IMM_B_val
  ldb_core.ldb_x86.tables.IMM_W_val
  ldb_core.ldb_x86.tables.IMM_Z_val
  ldb_core.ldb_x86.flow.NO_REG_val
  ldb_core.ite_ok

-- Proofs/LdbX86/Decode.lean
#assert_standard_axioms
  ldb_core.ldb_x86.decode.byte_at.spec
  ldb_core.ldb_x86.decode.legacy_pp.spec
  ldb_core.ldb_x86.decode.start.spec
  ldb_core.ldb_x86.decode.is_legacy.spec
  ldb_core.ldb_x86.decode.mod_ignored.spec
  ldb_core.ldb_x86.decode.modrm_ok.spec
  ldb_core.ldb_x86.decode.adjust_imm.spec
  ldb_core.ldb_x86.decode.imm_bytes.spec
  ldb_core.ldb_x86.decode.vex_prefixes_ok.spec
  ldb_core.ldb_x86.decode.vex_entry.spec
  ldb_core.ldb_x86.decode.apx_entry.spec
  ldb_core.ldb_x86.decode.is_3dnow.spec
  ldb_core.ldb_x86.decode.scan_prefixes_loop.body.spec
  ldb_core.ldb_x86.decode.scan_prefixes_loop.spec
  ldb_core.ldb_x86.decode.scan_prefixes.spec
  ldb_core.ldb_x86.decode.le.spec
  ldb_core.ldb_x86.decode.addressing.spec
  ldb_core.ldb_x86.decode.finish.spec
  ldb_core.ldb_x86.decode.DecPost_of_finish
  ldb_core.ldb_x86.decode.two_byte.spec
  ldb_core.ldb_x86.decode.vex.spec
  ldb_core.ldb_x86.decode.xop.spec
  ldb_core.ldb_x86.decode.evex.spec
  ldb_core.ldb_x86.decode.rex2.spec
  ldb_core.ldb_x86.decode.after_prefixes.spec
  ldb_core.ldb_x86.decode.decode.spec
  ldb_core.ldb_x86.decode.decode_fields_inside

-- Proofs/LdbX86/Window.lean
#assert_standard_axioms
  ldb_core.ldb_x86.decode.Window.min_length
  ldb_core.ldb_x86.decode.Window.getElem?_eq
  ldb_core.ldb_x86.decode.Window.getElem!_eq
  ldb_core.ldb_x86.decode.Window.index_usize_eq
  ldb_core.ldb_x86.decode.byte_at_congr
  ldb_core.ldb_x86.decode.leVal_congr
  ldb_core.ldb_x86.decode.le_congr
  ldb_core.ldb_x86.decode.addressing_congr
  ldb_core.ldb_x86.decode.ite_len_congr
  ldb_core.ldb_x86.decode.finish_congr
  ldb_core.ldb_x86.decode.two_byte_congr
  ldb_core.ldb_x86.decode.vex_congr
  ldb_core.ldb_x86.decode.xop_congr
  ldb_core.ldb_x86.decode.evex_congr
  ldb_core.ldb_x86.decode.rex2_congr
  ldb_core.ldb_x86.decode.after_prefixes_congr
  ldb_core.ldb_x86.decode.scan_prefixes_loop.body_congr
  ldb_core.ldb_x86.decode.scan_prefixes_congr
  ldb_core.ldb_x86.decode.scan_prefixes_empty
  ldb_core.ldb_x86.decode.index_from_eq
  ldb_core.ldb_x86.decode.decode_window
  ldb_core.ldb_x86.decode.decode_eq_decode_window

-- Proofs/LdbX86/Flow.lean
#assert_standard_axioms
  ldb_core.ldb_x86.flow.wrap_add
  ldb_core.ldb_x86.flow.is_legacy.spec
  ldb_core.ldb_x86.flow.next_address.spec
  ldb_core.ldb_x86.flow.short_branch.spec
  ldb_core.ldb_x86.flow.disp_val
  ldb_core.ldb_x86.flow.relative_target.spec
  ldb_core.ldb_x86.flow.has_memory_operand.spec
  ldb_core.ldb_x86.flow.is_vsib.spec
  ldb_core.ldb_x86.flow.memory_operand_unchecked.spec
  ldb_core.ldb_x86.flow.memory_operand.spec
  ldb_core.ldb_x86.flow.rm_operand.spec
  ldb_core.ldb_x86.flow.flow_0f.spec
  ldb_core.ldb_x86.flow.flow_one_byte.spec
  ldb_core.ldb_x86.flow.flow.spec
  ldb_core.ldb_x86.flow.writes_rsp.spec
  ldb_core.ldb_x86.flow.is_rep_string.spec
  ldb_core.ldb_x86.flow.is_endbr64.spec
  ldb_core.ldb_x86.flow.is_endbr32.spec
  ldb_core.ldb_x86.flow.is_nop.spec
  ldb_core.ldb_x86.flow.access_code.spec
  ldb_core.ldb_x86.flow.mem_access.spec

-- Proofs/LdbX86/Derived.lean
#assert_standard_axioms
  ldb_core.ldb_x86.Error.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_x86.Error.Insts.CoreCmpPartialEqError.eq.spec
  ldb_core.ldb_x86.Error.Insts.CoreConvertFromError.from.spec
  ldb_core.ldb_x86.Encoding.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_x86.Insn.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_x86.Insn.Insts.CoreCmpPartialEqInsn.eq.spec
  ldb_core.ldb_x86.Insn.modrm_mod.spec
  ldb_core.ldb_x86.Insn.modrm_reg.spec
  ldb_core.ldb_x86.Insn.modrm_rm.spec
  ldb_core.ldb_x86.decode.Prefixes.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_x86.decode.Prefixes.Insts.CoreCmpPartialEqPrefixes.eq.spec
  ldb_core.ldb_x86.flow.MemOperand.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_x86.flow.MemOperand.Insts.CoreCmpPartialEqMemOperand.eq.spec
  ldb_core.ldb_x86.flow.Operand.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_x86.flow.Operand.Insts.CoreCmpPartialEqOperand.eq.spec
  ldb_core.ldb_x86.flow.Flow.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_x86.flow.Flow.Insts.CoreCmpPartialEqFlow.eq.spec
  ldb_core.ldb_x86.flow.MemAccess.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_x86.flow.MemAccess.Insts.CoreCmpPartialEqMemAccess.eq.spec

-- Proofs/LdbX86/Total.lean
#assert_standard_axioms
  ldb_core.ldb_x86.decode_bounds
  ldb_core.ldb_x86.flow_direct_target
  ldb_core.ldb_x86.decode.byte_at_total
  ldb_core.ldb_x86.decode.legacy_pp_total
  ldb_core.ldb_x86.decode.start_total
  ldb_core.ldb_x86.decode.is_legacy_total
  ldb_core.ldb_x86.decode.mod_ignored_total
  ldb_core.ldb_x86.decode.modrm_ok_total
  ldb_core.ldb_x86.decode.adjust_imm_total
  ldb_core.ldb_x86.decode.imm_bytes_total
  ldb_core.ldb_x86.decode.vex_prefixes_ok_total
  ldb_core.ldb_x86.decode.vex_entry_total
  ldb_core.ldb_x86.decode.apx_entry_total
  ldb_core.ldb_x86.decode.is_3dnow_total
  ldb_core.ldb_x86.decode.scan_prefixes_total
  ldb_core.ldb_x86.decode.le_total
  ldb_core.ldb_x86.decode.addressing_total
  ldb_core.ldb_x86.decode.finish_total
  ldb_core.ldb_x86.decode.two_byte_total
  ldb_core.ldb_x86.decode.vex_total
  ldb_core.ldb_x86.decode.xop_total
  ldb_core.ldb_x86.decode.evex_total
  ldb_core.ldb_x86.decode.rex2_total
  ldb_core.ldb_x86.decode.after_prefixes_total
  ldb_core.ldb_x86.decode.decode_total
  ldb_core.ldb_x86.flow.is_legacy_total
  ldb_core.ldb_x86.flow.next_address_total
  ldb_core.ldb_x86.flow.short_branch_total
  ldb_core.ldb_x86.flow.relative_target_total
  ldb_core.ldb_x86.flow.has_memory_operand_total
  ldb_core.ldb_x86.flow.is_vsib_total
  ldb_core.ldb_x86.flow.memory_operand_unchecked_total
  ldb_core.ldb_x86.flow.memory_operand_total
  ldb_core.ldb_x86.flow.rm_operand_total
  ldb_core.ldb_x86.flow.flow_0f_total
  ldb_core.ldb_x86.flow.flow_one_byte_total
  ldb_core.ldb_x86.flow.flow_total
  ldb_core.ldb_x86.flow.writes_rsp_total
  ldb_core.ldb_x86.flow.is_rep_string_total
  ldb_core.ldb_x86.flow.is_endbr64_total
  ldb_core.ldb_x86.flow.is_endbr32_total
  ldb_core.ldb_x86.flow.is_nop_total
  ldb_core.ldb_x86.flow.access_code_total
  ldb_core.ldb_x86.flow.mem_access_total
  ldb_core.ldb_x86.Error_CoreCloneClone_clone_total
  ldb_core.ldb_x86.Error_CoreCmpPartialEqError_eq_total
  ldb_core.ldb_x86.Error_CoreConvertFromError_from_total
  ldb_core.ldb_x86.Encoding_CoreCloneClone_clone_total
  ldb_core.ldb_x86.Encoding_CoreCmpPartialEqEncoding_eq_total
  ldb_core.ldb_x86.Insn_CoreCloneClone_clone_total
  ldb_core.ldb_x86.Insn_CoreCmpPartialEqInsn_eq_total
  ldb_core.ldb_x86.Insn_modrm_mod_total
  ldb_core.ldb_x86.Insn_modrm_reg_total
  ldb_core.ldb_x86.Insn_modrm_rm_total
  ldb_core.ldb_x86.decode_Prefixes_CoreCloneClone_clone_total
  ldb_core.ldb_x86.decode_Prefixes_CoreCmpPartialEqPrefixes_eq_total
  ldb_core.ldb_x86.flow_MemOperand_CoreCloneClone_clone_total
  ldb_core.ldb_x86.flow_MemOperand_CoreCmpPartialEqMemOperand_eq_total
  ldb_core.ldb_x86.flow_Operand_CoreCloneClone_clone_total
  ldb_core.ldb_x86.flow_Operand_CoreCmpPartialEqOperand_eq_total
  ldb_core.ldb_x86.flow_Flow_CoreCloneClone_clone_total
  ldb_core.ldb_x86.flow_Flow_CoreCmpPartialEqFlow_eq_total
  ldb_core.ldb_x86.flow_MemAccess_CoreCloneClone_clone_total
  ldb_core.ldb_x86.flow_MemAccess_CoreCmpPartialEqMemAccess_eq_total

#assert_standard_axioms_in_modules Proofs.LdbX86
