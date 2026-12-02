/-
L1 for `ldb-dwarf`, stated plainly: each public function returns `ok` on every input, i.e. it
does not panic, overflow, index out of bounds or diverge. Corollaries of the `@[step]`
specifications in `Proofs/LdbDwarf/*.lean`, which also carry the postconditions (progress of
the cursors, bounds of returned offsets and slices). Every other function of the crate
(private helpers, loop bodies, derived impls) has its own `@[step]` triple there.
`AxiomCheck/LdbDwarf.lean` checks both.
-/
import Proofs.LdbDwarf.Die
import Proofs.LdbDwarf.Lists
import Proofs.LdbDwarf.Derived

open Aeneas Aeneas.Std Result

namespace ldb_core

namespace ldb_dwarf

theorem uleb_total (buf : Slice Std.U8) (off : Std.Usize) :
    Total (uleb buf off) :=
  total_of_spec (uleb.spec buf off)
theorem sleb_total (buf : Slice Std.U8) (off : Std.Usize) :
    Total (sleb buf off) :=
  total_of_spec (sleb.spec buf off)
theorem to_usize_total (v : Std.U64) :
    Total (to_usize v) :=
  total_of_spec (to_usize.spec v)
theorem add_total (a b : Std.Usize) :
    Total (add a b) :=
  total_of_spec (add.spec a b)
theorem add64_total (a b : Std.U64) :
    Total (add64 a b) :=
  total_of_spec (add64.spec a b)
theorem read_uint_total (buf : Slice Std.U8) (off : Std.Usize) (size : Std.U8) :
    Total (read_uint buf off size) :=
  total_of_spec (read_uint.spec buf off size)
theorem address_size_ok_total (size : Std.U8) :
    Total (address_size_ok size) :=
  total_of_spec (address_size_ok.spec size)
theorem max_address_total (size : Std.U8) :
    Total (max_address size) :=
  total_of_spec (max_address.spec size)

end ldb_dwarf

namespace ldb_dwarf.unit

theorem initial_length_at_total (sec : Slice Std.U8) (off : Std.Usize) :
    Total (initial_length_at sec off) :=
  total_of_spec (initial_length_at.spec sec off)
theorem read_offset_total (sec : Slice Std.U8) (off : Std.Usize) (offset_size : Std.U8) :
    Total (read_offset sec off offset_size) :=
  total_of_spec (read_offset.spec sec off offset_size)
theorem UnitHeader_unit_ref_offset_total (h : UnitHeader) (rel : Std.U64) :
    Total (UnitHeader.unit_ref_offset h rel) :=
  total_of_spec (UnitHeader.unit_ref_offset.spec h rel)
theorem next_unit_offset_total (sec : Slice Std.U8) (off : Std.Usize) :
    Total (next_unit_offset sec off) :=
  total_of_spec (next_unit_offset.spec sec off)
theorem unit_header_at_total (info : Slice Std.U8) (off : Std.Usize) :
    Total (unit_header_at info off) :=
  total_of_spec (unit_header_at.spec info off)
theorem type_unit_header_at_total (types : Slice Std.U8) (off : Std.Usize) :
    Total (type_unit_header_at types off) :=
  total_of_spec (type_unit_header_at.spec types off)

end ldb_dwarf.unit

namespace ldb_dwarf.abbrev

theorem decl_at_total (ab : Slice Std.U8) (off : Std.Usize) :
    Total (decl_at ab off) :=
  total_of_spec (decl_at.spec ab off)
theorem spec_at_total (ab : Slice Std.U8) (off : Std.Usize) :
    Total (spec_at ab off) :=
  total_of_spec (spec_at.spec ab off)
theorem specs_end_total (ab : Slice Std.U8) (specs_off : Std.Usize) :
    Total (specs_end ab specs_off) :=
  total_of_spec (specs_end.spec ab specs_off)
theorem scan_table_total (ab : Slice Std.U8) (start : Std.Usize) :
    Total (scan_table ab start) :=
  total_of_spec (scan_table.spec ab start)
theorem clear_slots_total (slots : Slice Std.Usize) :
    Total (clear_slots slots) :=
  total_of_spec (clear_slots.spec slots)
theorem index_table_total (ab : Slice Std.U8) (start : Std.Usize) (slots : Slice Std.Usize) :
    Total (index_table ab start slots) :=
  total_of_spec (index_table.spec ab start slots)
theorem find_linear_total (ab : Slice Std.U8) (start : Std.Usize) (code : Std.U64) :
    Total (find_linear ab start code) :=
  total_of_spec (find_linear.spec ab start code)
theorem Abbrevs_lookup_total (a : Abbrevs) (code : Std.U64) :
    Total (Abbrevs.lookup a code) :=
  total_of_spec (Abbrevs.lookup.spec a code)

end ldb_dwarf.abbrev

namespace ldb_dwarf.form

theorem value_at_total (sec : Slice Std.U8) (off : Std.Usize) (form : Std.U64) (ic : Std.I64) (enc : Encoding) :
    Total (value_at sec off form ic enc) :=
  total_of_spec (value_at.spec sec off form ic enc)
theorem skip_value_total (sec : Slice Std.U8) (off : Std.Usize) (form : Std.U64) (enc : Encoding) :
    Total (skip_value sec off form enc) :=
  total_of_spec (skip_value.spec sec off form enc)

end ldb_dwarf.form

namespace ldb_dwarf.tables

theorem string_at_total (sec : Slice Std.U8) (off : Std.U64) :
    Total (string_at sec off) :=
  total_of_spec (string_at.spec sec off)
theorem str_offset_total (sec : Slice Std.U8) (os : Std.U8) (base index : Std.U64) :
    Total (str_offset sec os base index) :=
  total_of_spec (str_offset.spec sec os base index)
theorem address_total (addr : Slice Std.U8) (size : Std.U8) (base index : Std.U64) :
    Total (address addr size base index) :=
  total_of_spec (address.spec addr size base index)
theorem list_offset_total (sec : Slice Std.U8) (os : Std.U8) (base index : Std.U64) :
    Total (list_offset sec os base index) :=
  total_of_spec (list_offset.spec sec os base index)
theorem attr_string_total (secs : Sections) (enc : form.Encoding) (base : Std.U64) (v : form.AttrValue) :
    Total (attr_string secs enc base v) :=
  total_of_spec (attr_string.spec secs enc base v)
theorem attr_address_total (addr : Slice Std.U8) (enc : form.Encoding) (base : Std.U64) (v : form.AttrValue) :
    Total (attr_address addr enc base v) :=
  total_of_spec (attr_address.spec addr enc base v)
theorem str_offsets_header_at_total (sec : Slice Std.U8) (off : Std.Usize) :
    Total (str_offsets_header_at sec off) :=
  total_of_spec (str_offsets_header_at.spec sec off)
theorem addr_header_at_total (sec : Slice Std.U8) (off : Std.Usize) :
    Total (addr_header_at sec off) :=
  total_of_spec (addr_header_at.spec sec off)
theorem list_table_header_at_total (sec : Slice Std.U8) (off : Std.Usize) :
    Total (list_table_header_at sec off) :=
  total_of_spec (list_table_header_at.spec sec off)
theorem entries_between_total (base e : Std.Usize) (size : Std.U8) :
    Total (entries_between base e size) :=
  total_of_spec (entries_between.spec base e size)
theorem section_offset_total (sec : Slice Std.U8) (off : Std.U64) :
    Total (section_offset sec off) :=
  total_of_spec (section_offset.spec sec off)

end ldb_dwarf.tables

namespace ldb_dwarf.die

theorem UnitBases_for_unit_total (h : unit.UnitHeader) :
    Total (UnitBases.for_unit h) :=
  total_of_spec (UnitBases.for_unit.spec h)
theorem UnitBases_with_skeleton_total (b s : UnitBases) (addr : Slice Std.U8) (size : Std.U8) :
    Total (UnitBases.with_skeleton b s addr size) :=
  total_of_spec (UnitBases.with_skeleton.spec b s addr size)
theorem Unit_new_total (sec : Slice Std.U8) (h : unit.UnitHeader) (a : abbrev.Abbrevs) :
    Total (Unit.new sec h a) :=
  total_of_spec (Unit.new.spec sec h a)
theorem Unit_die_at_total (u : Unit) (off : Std.Usize) :
    Total (Unit.die_at u off) :=
  total_of_spec (Unit.die_at.spec u off)
theorem Unit_root_total (u : Unit) :
    Total (Unit.root u) :=
  total_of_spec (Unit.root.spec u)
theorem Unit_next_attr_total (u : Unit) (c : AttrCursor) :
    Total (Unit.next_attr u c) :=
  total_of_spec (Unit.next_attr.spec u c)
theorem Unit_attrs_end_total (u : Unit) (d : Die) :
    Total (Unit.attrs_end u d) :=
  total_of_spec (Unit.attrs_end.spec u d)
theorem Unit_attr_total (u : Unit) (d : Die) (n : Std.U64) :
    Total (Unit.attr u d n) :=
  total_of_spec (Unit.attr.spec u d n)
theorem Unit_sibling_total (u : Unit) (d : Die) :
    Total (Unit.sibling u d) :=
  total_of_spec (Unit.sibling.spec u d)
theorem Unit_skip_children_total (u : Unit) (off : Std.Usize) :
    Total (Unit.skip_children u off) :=
  total_of_spec (Unit.skip_children.spec u off)
theorem Unit_first_child_total (u : Unit) (d : Die) :
    Total (Unit.first_child u d) :=
  total_of_spec (Unit.first_child.spec u d)
theorem Unit_bases_total (u : Unit) (addr : Slice Std.U8) :
    Total (Unit.bases u addr) :=
  total_of_spec (Unit.bases.spec u addr)

end ldb_dwarf.die

namespace ldb_dwarf.lists

theorem rnglist_entry_at_total (sec : Slice Std.U8) (off : Std.Usize) (size : Std.U8) :
    Total (rnglist_entry_at sec off size) :=
  total_of_spec (rnglist_entry_at.spec sec off size)
theorem range_v4_entry_at_total (sec : Slice Std.U8) (off : Std.Usize) (size : Std.U8) :
    Total (range_v4_entry_at sec off size) :=
  total_of_spec (range_v4_entry_at.spec sec off size)
theorem loclist_entry_at_total (sec : Slice Std.U8) (off : Std.Usize) (size : Std.U8) (gnu : Bool) :
    Total (loclist_entry_at sec off size gnu) :=
  total_of_spec (loclist_entry_at.spec sec off size gnu)
theorem loc_v4_entry_at_total (sec : Slice Std.U8) (off : Std.Usize) (size : Std.U8) :
    Total (loc_v4_entry_at sec off size) :=
  total_of_spec (loc_v4_entry_at.spec sec off size)
theorem range_entry_at_total (sec : Slice Std.U8) (off : Std.Usize) (ctx : ListContext) :
    Total (range_entry_at sec off ctx) :=
  total_of_spec (range_entry_at.spec sec off ctx)
theorem location_entry_at_total (sec : Slice Std.U8) (off : Std.Usize) (ctx : ListContext) :
    Total (location_entry_at sec off ctx) :=
  total_of_spec (location_entry_at.spec sec off ctx)
theorem next_range_total (sec : Slice Std.U8) (ctx : ListContext) (c : ListCursor) :
    Total (next_range sec ctx c) :=
  total_of_spec (next_range.spec sec ctx c)
theorem next_location_total (sec : Slice Std.U8) (ctx : ListContext) (c : ListCursor) :
    Total (next_location sec ctx c) :=
  total_of_spec (next_location.spec sec ctx c)

end ldb_dwarf.lists

end ldb_core
