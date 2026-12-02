/-
L1 for `ldb-bytes::read` and `ldb-elf`, stated plainly: each public function returns `ok` on
every input, i.e. it does not panic, overflow, index out of bounds or diverge. These are
corollaries of the `@[step]` specifications in `Proofs/LdbBytes/Read.lean` and
`Proofs/LdbElf/*.lean`, which also carry the postconditions; `AxiomCheck/LdbBytes.lean` and
`AxiomCheck/LdbElf.lean` check both.

`Usize` is not fixed to 64 bits in the Aeneas model, so these hold on 32-bit hosts too.
-/
import Proofs.LdbElf.Symbols
import Proofs.LdbElf.Notes
import Proofs.LdbElf.Dynamic
import Proofs.LdbElf.Derived

open Aeneas Aeneas.Std Result

namespace ldb_core

namespace ldb_bytes.read

theorem range_end_total (buf : Slice Std.U8) (off len : Std.Usize) : Total (range_end buf off len) :=
  total_of_spec (range_end.spec buf off len)
theorem u8_at_total (buf : Slice Std.U8) (off : Std.Usize) : Total (u8_at buf off) :=
  total_of_spec (u8_at.spec buf off)
theorem u16_le_total (buf : Slice Std.U8) (off : Std.Usize) : Total (u16_le buf off) :=
  total_of_spec (u16_le.spec buf off)
theorem u24_le_total (buf : Slice Std.U8) (off : Std.Usize) : Total (u24_le buf off) :=
  total_of_spec (u24_le.spec buf off)
theorem u32_le_total (buf : Slice Std.U8) (off : Std.Usize) : Total (u32_le buf off) :=
  total_of_spec (u32_le.spec buf off)
theorem u64_le_total (buf : Slice Std.U8) (off : Std.Usize) : Total (u64_le buf off) :=
  total_of_spec (u64_le.spec buf off)
theorem i64_le_total (buf : Slice Std.U8) (off : Std.Usize) : Total (i64_le buf off) :=
  total_of_spec (i64_le.spec buf off)
theorem sub_total (buf : Slice Std.U8) (off len : Std.Usize) : Total (sub buf off len) :=
  total_of_spec (sub.spec buf off len)
theorem tail_total (buf : Slice Std.U8) (off : Std.Usize) : Total (tail buf off) :=
  total_of_spec (tail.spec buf off)
theorem usize_from_u64_total (v : Std.U64) : Total (usize_from_u64 v) :=
  total_of_spec (usize_from_u64.spec v)
theorem sub_u64_total (buf : Slice Std.U8) (off len : Std.U64) : Total (sub_u64 buf off len) :=
  total_of_spec (sub_u64.spec buf off len)
theorem cstr_at_total (buf : Slice Std.U8) (off : Std.Usize) : Total (cstr_at buf off) :=
  total_of_spec (cstr_at.spec buf off)

end ldb_bytes.read

namespace ldb_elf

theorem parse_file_header_total (data : Slice Std.U8) : Total (parse_file_header data) :=
  total_of_spec (parse_file_header.spec data)
theorem parse_total (data : Slice Std.U8) : Total (Elf.parse data) :=
  total_of_spec (Elf.parse.spec data)
theorem to_usize_total (v : Std.U64) : Total (to_usize v) := total_of_spec (to_usize.spec v)
theorem string_at_total (table : Slice Std.U8) (off : Std.U64) : Total (string_at table off) :=
  total_of_spec (string_at.spec table off)
theorem section_total (elf : Elf) (i : Std.Usize) : Total (Elf.section elf i) :=
  total_of_spec (Elf.section.spec elf i)
theorem program_header_total (elf : Elf) (i : Std.Usize) : Total (Elf.program_header elf i) :=
  total_of_spec (Elf.program_header.spec elf i)
theorem section_data_total (elf : Elf) (sh : SectionHeader) : Total (Elf.section_data elf sh) :=
  total_of_spec (Elf.section_data.spec elf sh)
theorem segment_data_total (elf : Elf) (ph : ProgramHeader) : Total (Elf.segment_data elf ph) :=
  total_of_spec (Elf.segment_data.spec elf ph)
theorem section_name_table_total (elf : Elf) : Total (Elf.section_name_table elf) :=
  total_of_spec (Elf.section_name_table.spec elf)
theorem section_name_total (elf : Elf) (sh : SectionHeader) : Total (Elf.section_name elf sh) :=
  total_of_spec (Elf.section_name.spec elf sh)
theorem section_index_by_name_total (elf : Elf) («name» : Slice Std.U8) :
    Total (Elf.section_index_by_name elf «name») :=
  total_of_spec (Elf.section_index_by_name.spec elf «name»)
theorem section_index_by_type_total (elf : Elf) (t : Std.U32) :
    Total (Elf.section_index_by_type elf t) :=
  total_of_spec (Elf.section_index_by_type.spec elf t)
theorem program_header_index_by_type_total (elf : Elf) (t : Std.U32) :
    Total (Elf.program_header_index_by_type elf t) :=
  total_of_spec (Elf.program_header_index_by_type.spec elf t)
theorem compression_header_total (elf : Elf) (sh : SectionHeader) :
    Total (Elf.compression_header elf sh) :=
  total_of_spec (Elf.compression_header.spec elf sh)
theorem vaddr_to_offset_total (elf : Elf) (addr : Std.U64) : Total (Elf.vaddr_to_offset elf addr) :=
  total_of_spec (Elf.vaddr_to_offset.spec elf addr)

theorem symbol_table_at_total (elf : Elf) (i : Std.Usize) :
    Total (symbols.Elf.symbol_table_at elf i) :=
  total_of_spec (symbols.Elf.symbol_table_at.spec elf i)
theorem symtab_total (elf : Elf) : Total (symbols.Elf.symtab elf) :=
  total_of_spec (symbols.Elf.symtab.spec elf)
theorem dynsym_total (elf : Elf) : Total (symbols.Elf.dynsym elf) :=
  total_of_spec (symbols.Elf.dynsym.spec elf)
theorem symbol_total (t : symbols.SymbolTable) (i : Std.Usize) :
    Total (symbols.SymbolTable.symbol t i) :=
  total_of_spec (symbols.SymbolTable.symbol.spec t i)
theorem symbol_name_total (t : symbols.SymbolTable) (s : symbols.Symbol) :
    Total (symbols.SymbolTable.symbol_name t s) :=
  total_of_spec (symbols.SymbolTable.symbol_name.spec t s)

theorem note_header_at_total (data : Slice Std.U8) (off align : Std.Usize) :
    Total (notes.note_header_at data off align) :=
  total_of_spec (notes.note_header_at.spec data off align)
theorem note_at_total (data : Slice Std.U8) (off align : Std.Usize) :
    Total (notes.note_at data off align) :=
  total_of_spec (notes.note_at.spec data off align)
theorem is_gnu_total («name» : Slice Std.U8) : Total (notes.is_gnu «name») :=
  total_of_spec (notes.is_gnu.spec «name»)
theorem build_id_note_total (data : Slice Std.U8) (align : Std.Usize) :
    Total (notes.build_id_note data align) :=
  total_of_spec (notes.build_id_note.spec data align)
theorem build_id_in_total (data : Slice Std.U8) (align : Std.Usize) :
    Total (notes.build_id_in data align) :=
  total_of_spec (notes.build_id_in.spec data align)
theorem build_id_total (elf : Elf) : Total (notes.Elf.build_id elf) :=
  total_of_spec (notes.Elf.build_id.spec elf)

theorem dynamic_total (elf : Elf) : Total (dynamic.Elf.dynamic elf) :=
  total_of_spec (dynamic.Elf.dynamic.spec elf)
theorem dynamic_table_new_total (data strings : Slice Std.U8) :
    Total (dynamic.DynamicTable.new data strings) :=
  total_of_spec (dynamic.DynamicTable.new.spec data strings)
theorem dynamic_entry_total (t : dynamic.DynamicTable) (i : Std.Usize) :
    Total (dynamic.DynamicTable.entry t i) :=
  total_of_spec (dynamic.DynamicTable.entry.spec t i)
theorem dynamic_string_total (t : dynamic.DynamicTable) (e : dynamic.DynamicEntry) :
    Total (dynamic.DynamicTable.string t e) :=
  total_of_spec (dynamic.DynamicTable.string.spec t e)
theorem dynamic_find_total (t : dynamic.DynamicTable) (tag : Std.I64) :
    Total (dynamic.DynamicTable.find t tag) :=
  total_of_spec (dynamic.DynamicTable.find.spec t tag)

end ldb_elf

end ldb_core
