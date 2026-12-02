/-
Axiom check for `ldb-elf` (run by `lake build`, so by `scripts/check.sh`): every theorem
listed, and every declaration of the proof modules under `Proofs.LdbElf`, depends only on
`propext`, `Classical.choice` and `Quot.sound`; otherwise this file fails to build.
Add the main theorems of each new proof file of the crate to the list. Files of other
crates go in their own `AxiomCheck/<Crate>.lean`; the gate picks every file here up.
-/
import AxiomCheck.Tool
import Proofs.LdbElf.Total
import Proofs.LdbElf.Derived

-- L1, plain statements (Proofs/LdbElf/Total.lean), including ldb_bytes::read
#assert_standard_axioms
  ldb_core.ldb_bytes.read.range_end_total
  ldb_core.ldb_bytes.read.u8_at_total
  ldb_core.ldb_bytes.read.u16_le_total
  ldb_core.ldb_bytes.read.u24_le_total
  ldb_core.ldb_bytes.read.u32_le_total
  ldb_core.ldb_bytes.read.u64_le_total
  ldb_core.ldb_bytes.read.i64_le_total
  ldb_core.ldb_bytes.read.sub_total
  ldb_core.ldb_bytes.read.tail_total
  ldb_core.ldb_bytes.read.usize_from_u64_total
  ldb_core.ldb_bytes.read.sub_u64_total
  ldb_core.ldb_bytes.read.cstr_at_total
  ldb_core.ldb_elf.parse_file_header_total
  ldb_core.ldb_elf.parse_total
  ldb_core.ldb_elf.to_usize_total
  ldb_core.ldb_elf.string_at_total
  ldb_core.ldb_elf.section_total
  ldb_core.ldb_elf.program_header_total
  ldb_core.ldb_elf.section_data_total
  ldb_core.ldb_elf.segment_data_total
  ldb_core.ldb_elf.section_name_table_total
  ldb_core.ldb_elf.section_name_total
  ldb_core.ldb_elf.section_index_by_name_total
  ldb_core.ldb_elf.section_index_by_type_total
  ldb_core.ldb_elf.program_header_index_by_type_total
  ldb_core.ldb_elf.compression_header_total
  ldb_core.ldb_elf.vaddr_to_offset_total
  ldb_core.ldb_elf.symbol_table_at_total
  ldb_core.ldb_elf.symtab_total
  ldb_core.ldb_elf.dynsym_total
  ldb_core.ldb_elf.symbol_total
  ldb_core.ldb_elf.symbol_name_total
  ldb_core.ldb_elf.note_header_at_total
  ldb_core.ldb_elf.note_at_total
  ldb_core.ldb_elf.is_gnu_total
  ldb_core.ldb_elf.build_id_note_total
  ldb_core.ldb_elf.build_id_in_total
  ldb_core.ldb_elf.build_id_total
  ldb_core.ldb_elf.dynamic_total
  ldb_core.ldb_elf.dynamic_table_new_total
  ldb_core.ldb_elf.dynamic_entry_total
  ldb_core.ldb_elf.dynamic_string_total
  ldb_core.ldb_elf.dynamic_find_total

-- @[step] specifications (Proofs/LdbElf/Elf.lean)
#assert_standard_axioms
  ldb_core.ldb_elf.to_usize.spec
  ldb_core.ldb_elf.string_at.spec
  ldb_core.ldb_elf.name_is.spec
  ldb_core.ldb_elf.entry_offset.spec
  ldb_core.ldb_elf.range_ok.spec
  ldb_core.ldb_elf.table_fits.spec
  ldb_core.ldb_elf.parse_section_header.spec
  ldb_core.ldb_elf.parse_program_header.spec
  ldb_core.ldb_elf.parse_file_header.spec
  ldb_core.ldb_elf.Elf.parse.spec
  ldb_core.ldb_elf.Elf.impl.data.spec
  ldb_core.ldb_elf.Elf.impl.header.spec
  ldb_core.ldb_elf.Elf.section_count.spec
  ldb_core.ldb_elf.Elf.section_name_table_index.spec
  ldb_core.ldb_elf.Elf.program_header_count.spec
  ldb_core.ldb_elf.SectionHeader.is_compressed.spec
  ldb_core.ldb_elf.Elf.section.spec
  ldb_core.ldb_elf.Elf.program_header.spec
  ldb_core.ldb_elf.Elf.section_data.spec
  ldb_core.ldb_elf.Elf.segment_data.spec
  ldb_core.ldb_elf.Elf.section_name_table.spec
  ldb_core.ldb_elf.Elf.section_name.spec
  ldb_core.ldb_elf.Elf.compression_header.spec
  ldb_core.ldb_elf.Elf.section_index_by_type.spec
  ldb_core.ldb_elf.Elf.program_header_index_by_type.spec
  ldb_core.ldb_elf.Elf.find_section_named.spec
  ldb_core.ldb_elf.Elf.section_index_by_name.spec
  ldb_core.ldb_elf.Elf.vaddr_to_offset.spec

-- @[step] specifications (Proofs/LdbElf/Symbols.lean)
#assert_standard_axioms
  ldb_core.ldb_elf.symbols.Symbol.bind.spec
  ldb_core.ldb_elf.symbols.Symbol.kind.spec
  ldb_core.ldb_elf.symbols.Symbol.visibility.spec
  ldb_core.ldb_elf.symbols.SymbolTable.impl.count.spec
  ldb_core.ldb_elf.symbols.SymbolTable.impl.strings.spec
  ldb_core.ldb_elf.symbols.SymbolTable.symbol.spec
  ldb_core.ldb_elf.symbols.SymbolTable.symbol_name.spec
  ldb_core.ldb_elf.symbols.Elf.symbol_table_at.spec
  ldb_core.ldb_elf.symbols.Elf.symtab.spec
  ldb_core.ldb_elf.symbols.Elf.dynsym.spec

-- @[step] specifications (Proofs/LdbElf/Notes.lean)
#assert_standard_axioms
  ldb_core.ldb_elf.notes.note_align.spec
  ldb_core.ldb_elf.notes.align_up.spec
  ldb_core.ldb_elf.notes.note_header_at.spec
  ldb_core.ldb_elf.notes.note_at.spec
  ldb_core.ldb_elf.notes.is_gnu.spec
  ldb_core.ldb_elf.notes.is_build_id.spec
  ldb_core.ldb_elf.notes.build_id_note.spec
  ldb_core.ldb_elf.notes.build_id_in.spec
  ldb_core.ldb_elf.notes.Elf.section_build_id.spec
  ldb_core.ldb_elf.notes.Elf.segment_build_id.spec
  ldb_core.ldb_elf.notes.Elf.build_id_in_sections.spec
  ldb_core.ldb_elf.notes.Elf.build_id_in_segments.spec
  ldb_core.ldb_elf.notes.Elf.build_id.spec

-- @[step] specifications (Proofs/LdbElf/Dynamic.lean)
#assert_standard_axioms
  ldb_core.ldb_elf.dynamic.entry_at.spec
  ldb_core.ldb_elf.dynamic.count_until_null.spec
  ldb_core.ldb_elf.dynamic.DynamicTable.new.spec
  ldb_core.ldb_elf.dynamic.DynamicTable.impl.count.spec
  ldb_core.ldb_elf.dynamic.DynamicTable.entry.spec
  ldb_core.ldb_elf.dynamic.DynamicTable.string.spec
  ldb_core.ldb_elf.dynamic.DynamicTable.find.spec
  ldb_core.ldb_elf.dynamic.Elf.dynamic_strings.spec
  ldb_core.ldb_elf.dynamic.Elf.dynamic.spec

-- Derived Clone/PartialEq (Proofs/LdbElf/Derived.lean); left out of the old
-- `#print axioms` list because Lean wraps the output for these long names
#assert_standard_axioms
  ldb_core.ldb_elf.dynamic.DynamicEntry.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.dynamic.DynamicEntry.Insts.CoreCmpPartialEqDynamicEntry.eq.spec
  ldb_core.ldb_elf.dynamic.DynamicTable.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.dynamic.DynamicTable.Insts.CoreCmpPartialEqDynamicTable.eq.spec
  ldb_core.ldb_elf.Error.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.Error.Insts.CoreCmpPartialEqError.eq.spec
  ldb_core.ldb_elf.FileHeader.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.FileHeader.Insts.CoreCmpPartialEqFileHeader.eq.spec
  ldb_core.ldb_elf.SectionHeader.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.SectionHeader.Insts.CoreCmpPartialEqSectionHeader.eq.spec
  ldb_core.ldb_elf.ProgramHeader.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.ProgramHeader.Insts.CoreCmpPartialEqProgramHeader.eq.spec
  ldb_core.ldb_elf.CompressionHeader.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.CompressionHeader.Insts.CoreCmpPartialEqCompressionHeader.eq.spec
  ldb_core.ldb_elf.Elf.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.notes.Note.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.notes.Note.Insts.CoreCmpPartialEqNote.eq.spec
  ldb_core.ldb_elf.notes.NoteHeader.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.notes.NoteHeader.Insts.CoreCmpPartialEqNoteHeader.eq.spec
  ldb_core.ldb_elf.symbols.Symbol.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.symbols.Symbol.Insts.CoreCmpPartialEqSymbol.eq.spec
  ldb_core.ldb_elf.symbols.SymbolTable.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_elf.symbols.SymbolTable.Insts.CoreCmpPartialEqSymbolTable.eq.spec

#assert_standard_axioms_in_modules Proofs.LdbElf
