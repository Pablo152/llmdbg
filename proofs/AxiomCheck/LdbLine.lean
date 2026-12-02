/-
Axiom check for `ldb-line` (run by `lake build`, so by `scripts/check.sh`): every theorem
listed, and every declaration of the proof modules under `Proofs.LdbLine`, depends only on
`propext`, `Classical.choice` and `Quot.sound`; otherwise this file fails to build.
-/
import AxiomCheck.Tool
import Proofs.LdbLine.Total

-- Main results and L1, plain statements (Proofs/LdbLine/Total.lean)
#assert_standard_axioms
  ldb_core.total_of_spec
  ldb_core.ldb_line.step_progress
  ldb_core.ldb_line.parse_unit_infix
  ldb_core.ldb_line.string_infix
  ldb_core.ldb_line.md5_infix
  ldb_core.ldb_line.find_row_no_progress_unreachable
  ldb_core.ldb_line.find_define_file_no_progress_unreachable
  ldb_core.ldb_line.next_unit_offset_progress
  ldb_core.ldb_line.add_total
  ldb_core.ldb_line.to_usize_total
  ldb_core.ldb_line.leb_error_total
  ldb_core.ldb_line.uleb_total
  ldb_core.ldb_line.sleb_total
  ldb_core.ldb_line.uint_le_total
  ldb_core.ldb_line.uint_le_bytes_total
  ldb_core.ldb_line.offset_at_total
  ldb_core.ldb_line.cstr_end_total
  ldb_core.ldb_line.skip_ulebs_total
  ldb_core.ldb_line.unit_bounds_total
  ldb_core.ldb_line.next_unit_offset_total
  ldb_core.ldb_line.v4_count_dirs_total
  ldb_core.ldb_line.v4_file_end_total
  ldb_core.ldb_line.v4_file_entry_total
  ldb_core.ldb_line.v4_count_files_total
  ldb_core.ldb_line.v4_nth_dir_total
  ldb_core.ldb_line.v4_nth_file_total
  ldb_core.ldb_line.form_supported_total
  ldb_core.ldb_line.check_format_total
  ldb_core.ldb_line.block_total
  ldb_core.ldb_line.read_form_total
  ldb_core.ldb_line.apply_total
  ldb_core.ldb_line.v5_entry_total
  ldb_core.ldb_line.v5_nth_entry_total
  ldb_core.ldb_line.v5_list_total
  ldb_core.ldb_line.header_start_total
  ldb_core.ldb_line.header_fields_total
  ldb_core.ldb_line.header_tables_total
  ldb_core.ldb_line.parse_header_total
  ldb_core.ldb_line.parse_total
  ldb_core.ldb_line.header_total
  ldb_core.ldb_line.unit_total
  ldb_core.ldb_line.program_next_unit_offset_total
  ldb_core.ldb_line.program_offset_total
  ldb_core.ldb_line.program_end_total
  ldb_core.ldb_line.standard_opcode_length_total
  ldb_core.ldb_line.registers_initial_total
  ldb_core.ldb_line.initial_registers_total
  ldb_core.ldb_line.directory_at_total
  ldb_core.ldb_line.file_at_total
  ldb_core.ldb_line.directory_entry_total
  ldb_core.ldb_line.file_entry_total
  ldb_core.ldb_line.directory_total
  ldb_core.ldb_line.file_total
  ldb_core.ldb_line.string_in_total
  ldb_core.ldb_line.string_total
  ldb_core.ldb_line.md5_total
  ldb_core.ldb_line.after_row_total
  ldb_core.ldb_line.emit_total
  ldb_core.ldb_line.no_row_total
  ldb_core.ldb_line.advance_total
  ldb_core.ldb_line.special_total
  ldb_core.ldb_line.extended_total
  ldb_core.ldb_line.step_total
  ldb_core.ldb_line.define_file_at_total
  ldb_core.ldb_line.find_define_file_total
  ldb_core.ldb_line.find_row_total

-- @[step] specifications (Proofs/LdbLine/Helpers.lean)
#assert_standard_axioms
  ldb_core.ldb_line.add.spec
  ldb_core.ldb_line.to_usize.spec
  ldb_core.ldb_line.leb_error.spec
  ldb_core.ldb_line.uleb.spec
  ldb_core.ldb_line.sleb.spec
  ldb_core.ldb_line.uint_le_bytes_loop.body.spec
  ldb_core.ldb_line.uint_le_bytes.spec
  ldb_core.ldb_line.uint_le.spec
  ldb_core.ldb_line.offset_at.spec
  ldb_core.ldb_line.cstr_end.spec
  ldb_core.ldb_line.skip_ulebs_loop.body.spec
  ldb_core.ldb_line.skip_ulebs.spec
  ldb_core.ldb_line.unit_bounds.spec
  ldb_core.ldb_line.next_unit_offset.spec

-- @[step] specifications (Proofs/LdbLine/Tables.lean)
#assert_standard_axioms
  ldb_core.ldb_line.v4_count_dirs_loop.body.spec
  ldb_core.ldb_line.v4_count_dirs.spec
  ldb_core.ldb_line.v4_file_end.spec
  ldb_core.ldb_line.v4_file_entry.spec
  ldb_core.ldb_line.v4_count_files_loop.body.spec
  ldb_core.ldb_line.v4_count_files.spec
  ldb_core.ldb_line.v4_nth_dir_loop.body.spec
  ldb_core.ldb_line.v4_nth_dir.spec
  ldb_core.ldb_line.v4_nth_file_loop.body.spec
  ldb_core.ldb_line.v4_nth_file.spec
  ldb_core.ldb_line.form_supported.spec
  ldb_core.ldb_line.check_format_loop.body.spec
  ldb_core.ldb_line.check_format.spec
  ldb_core.ldb_line.block.spec
  ldb_core.ldb_line.read_form.spec
  ldb_core.ldb_line.apply.spec
  ldb_core.ldb_line.v5_entry_loop.body.spec
  ldb_core.ldb_line.v5_entry.spec
  ldb_core.ldb_line.v5_nth_entry_loop.body.spec
  ldb_core.ldb_line.v5_nth_entry.spec
  ldb_core.ldb_line.v5_list.spec

-- @[step] specifications (Proofs/LdbLine/Header.lean)
#assert_standard_axioms
  ldb_core.ldb_line.header_start.spec
  ldb_core.ldb_line.header_fields.spec
  ldb_core.ldb_line.header_tables.spec
  ldb_core.ldb_line.parse_header.spec
  ldb_core.ldb_line.LineProgram.parse.spec
  ldb_core.ldb_line.LineProgram.impl.header.spec
  ldb_core.ldb_line.LineProgram.impl.unit.spec
  ldb_core.ldb_line.LineProgram.next_unit_offset.spec
  ldb_core.ldb_line.LineProgram.program_offset.spec
  ldb_core.ldb_line.LineProgram.program_end.spec
  ldb_core.ldb_line.LineProgram.standard_opcode_length.spec
  ldb_core.ldb_line.program.Registers.initial.spec
  ldb_core.ldb_line.LineProgram.initial_registers.spec
  ldb_core.ldb_line.LineProgram.directory_at.spec
  ldb_core.ldb_line.LineProgram.file_at.spec
  ldb_core.ldb_line.LineProgram.directory_entry.spec
  ldb_core.ldb_line.LineProgram.file_entry.spec
  ldb_core.ldb_line.LineProgram.directory.spec
  ldb_core.ldb_line.string_in.spec
  ldb_core.ldb_line.LineProgram.string.spec
  ldb_core.ldb_line.LineProgram.md5.spec

-- @[step] specifications (Proofs/LdbLine/Program.lean)
#assert_standard_axioms
  ldb_core.ldb_line.program.after_row.spec
  ldb_core.ldb_line.program.emit.spec
  ldb_core.ldb_line.program.no_row.spec
  ldb_core.ldb_line.program.advance.spec
  ldb_core.ldb_line.program.special.spec
  ldb_core.ldb_line.program.LineProgram.extended.spec
  ldb_core.ldb_line.program.LineProgram.step.spec
  ldb_core.ldb_line.program.LineProgram.define_file_at.spec
  ldb_core.ldb_line.program.LineProgram.find_define_file_loop.body.spec
  ldb_core.ldb_line.program.LineProgram.find_define_file.spec
  ldb_core.ldb_line.program.LineProgram.find_row_loop.body.spec
  ldb_core.ldb_line.program.LineProgram.find_row.spec
  ldb_core.ldb_line.LineProgram.file.spec

-- @[step] specifications (Proofs/LdbLine/Derived.lean)
#assert_standard_axioms
  ldb_core.ldb_line.Error.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_line.Error.Insts.CoreCmpPartialEqError.eq.spec
  ldb_core.ldb_line.Error.Insts.CoreConvertFromError.from.spec
  ldb_core.ldb_line.StrRef.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_line.StrRef.Insts.CoreCmpPartialEqStrRef.eq.spec
  ldb_core.ldb_line.Entry.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_line.Entry.Insts.CoreCmpPartialEqEntry.eq.spec
  ldb_core.ldb_line.UnitBounds.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_line.UnitBounds.Insts.CoreCmpPartialEqUnitBounds.eq.spec
  ldb_core.ldb_line.LineHeader.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_line.LineHeader.Insts.CoreCmpPartialEqLineHeader.eq.spec
  ldb_core.ldb_line.LineProgram.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_line.Value.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_line.Value.Insts.CoreCmpPartialEqValue.eq.spec
  ldb_core.ldb_line.program.Registers.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_line.program.Registers.Insts.CoreCmpPartialEqRegisters.eq.spec
  ldb_core.ldb_line.program.Step.Insts.CoreCloneClone.clone.spec

#assert_standard_axioms_in_modules Proofs.LdbLine
