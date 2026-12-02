/-
Axiom check for `ldb-dwarf` (run by `lake build`, so by `scripts/check.sh`): every theorem
listed, and every declaration of the proof modules under `Proofs.LdbDwarf`, depends only on
`propext`, `Classical.choice` and `Quot.sound`; otherwise this file fails to build.
-/
import AxiomCheck.Tool
import Proofs.LdbDwarf.Total

-- L1, plain statements (Proofs/LdbDwarf/Total.lean)
#assert_standard_axioms
  ldb_core.ldb_dwarf.uleb_total
  ldb_core.ldb_dwarf.sleb_total
  ldb_core.ldb_dwarf.to_usize_total
  ldb_core.ldb_dwarf.add_total
  ldb_core.ldb_dwarf.add64_total
  ldb_core.ldb_dwarf.read_uint_total
  ldb_core.ldb_dwarf.address_size_ok_total
  ldb_core.ldb_dwarf.max_address_total
  ldb_core.ldb_dwarf.unit.initial_length_at_total
  ldb_core.ldb_dwarf.unit.read_offset_total
  ldb_core.ldb_dwarf.unit.UnitHeader_unit_ref_offset_total
  ldb_core.ldb_dwarf.unit.next_unit_offset_total
  ldb_core.ldb_dwarf.unit.unit_header_at_total
  ldb_core.ldb_dwarf.unit.type_unit_header_at_total
  ldb_core.ldb_dwarf.abbrev.decl_at_total
  ldb_core.ldb_dwarf.abbrev.spec_at_total
  ldb_core.ldb_dwarf.abbrev.specs_end_total
  ldb_core.ldb_dwarf.abbrev.scan_table_total
  ldb_core.ldb_dwarf.abbrev.clear_slots_total
  ldb_core.ldb_dwarf.abbrev.index_table_total
  ldb_core.ldb_dwarf.abbrev.find_linear_total
  ldb_core.ldb_dwarf.abbrev.Abbrevs_lookup_total
  ldb_core.ldb_dwarf.form.value_at_total
  ldb_core.ldb_dwarf.form.skip_value_total
  ldb_core.ldb_dwarf.tables.string_at_total
  ldb_core.ldb_dwarf.tables.str_offset_total
  ldb_core.ldb_dwarf.tables.address_total
  ldb_core.ldb_dwarf.tables.list_offset_total
  ldb_core.ldb_dwarf.tables.attr_string_total
  ldb_core.ldb_dwarf.tables.attr_address_total
  ldb_core.ldb_dwarf.tables.str_offsets_header_at_total
  ldb_core.ldb_dwarf.tables.addr_header_at_total
  ldb_core.ldb_dwarf.tables.list_table_header_at_total
  ldb_core.ldb_dwarf.tables.entries_between_total
  ldb_core.ldb_dwarf.tables.section_offset_total
  ldb_core.ldb_dwarf.die.UnitBases_for_unit_total
  ldb_core.ldb_dwarf.die.UnitBases_with_skeleton_total
  ldb_core.ldb_dwarf.die.Unit_new_total
  ldb_core.ldb_dwarf.die.Unit_die_at_total
  ldb_core.ldb_dwarf.die.Unit_root_total
  ldb_core.ldb_dwarf.die.Unit_next_attr_total
  ldb_core.ldb_dwarf.die.Unit_attrs_end_total
  ldb_core.ldb_dwarf.die.Unit_attr_total
  ldb_core.ldb_dwarf.die.Unit_sibling_total
  ldb_core.ldb_dwarf.die.Unit_skip_children_total
  ldb_core.ldb_dwarf.die.Unit_first_child_total
  ldb_core.ldb_dwarf.die.Unit_bases_total
  ldb_core.ldb_dwarf.lists.rnglist_entry_at_total
  ldb_core.ldb_dwarf.lists.range_v4_entry_at_total
  ldb_core.ldb_dwarf.lists.loclist_entry_at_total
  ldb_core.ldb_dwarf.lists.loc_v4_entry_at_total
  ldb_core.ldb_dwarf.lists.range_entry_at_total
  ldb_core.ldb_dwarf.lists.location_entry_at_total
  ldb_core.ldb_dwarf.lists.next_range_total
  ldb_core.ldb_dwarf.lists.next_location_total

-- @[step] specifications with postconditions (Proofs/LdbDwarf/Lib.lean)
#assert_standard_axioms
  ldb_core.ldb_dwarf.uleb.spec
  ldb_core.ldb_dwarf.sleb.spec
  ldb_core.ldb_dwarf.read_uint.spec
  ldb_core.ldb_dwarf.to_usize.spec
  ldb_core.ldb_dwarf.add.spec
  ldb_core.ldb_dwarf.add64.spec
  ldb_core.ldb_dwarf.address_size_ok.spec
  ldb_core.ldb_dwarf.max_address.spec
  ldb_core.ldb_dwarf.leb_error.spec

-- @[step] specifications with postconditions (Proofs/LdbDwarf/Unit.lean)
#assert_standard_axioms
  ldb_core.ldb_dwarf.unit.initial_length_at.spec
  ldb_core.ldb_dwarf.unit.next_unit_offset.spec
  ldb_core.ldb_dwarf.unit.read_offset.spec
  ldb_core.ldb_dwarf.unit.UnitHeader.unit_ref_offset.spec
  ldb_core.ldb_dwarf.unit.header_at.spec
  ldb_core.ldb_dwarf.unit.unit_header_at.spec
  ldb_core.ldb_dwarf.unit.type_unit_header_at.spec

-- @[step] specifications with postconditions (Proofs/LdbDwarf/Abbrev.lean)
#assert_standard_axioms
  ldb_core.ldb_dwarf.abbrev.decl_at.spec
  ldb_core.ldb_dwarf.abbrev.spec_at.spec
  ldb_core.ldb_dwarf.abbrev.specs_end.spec
  ldb_core.ldb_dwarf.abbrev.scan_table.spec
  ldb_core.ldb_dwarf.abbrev.clear_slots.spec
  ldb_core.ldb_dwarf.abbrev.fill_slots.spec
  ldb_core.ldb_dwarf.abbrev.index_table.spec
  ldb_core.ldb_dwarf.abbrev.find_linear.spec
  ldb_core.ldb_dwarf.abbrev.Abbrevs.lookup.spec

-- @[step] specifications with postconditions (Proofs/LdbDwarf/Form.lean)
#assert_standard_axioms
  ldb_core.ldb_dwarf.form.fixed.spec
  ldb_core.ldb_dwarf.form.counted_fixed.spec
  ldb_core.ldb_dwarf.form.counted_uleb.spec
  ldb_core.ldb_dwarf.form.direct_value_at.spec
  ldb_core.ldb_dwarf.form.value_at.spec
  ldb_core.ldb_dwarf.form.skip_value.spec

-- @[step] specifications with postconditions (Proofs/LdbDwarf/Tables.lean)
#assert_standard_axioms
  ldb_core.ldb_dwarf.tables.string_at.spec
  ldb_core.ldb_dwarf.tables.entry_off.spec
  ldb_core.ldb_dwarf.tables.attr_string.spec
  ldb_core.ldb_dwarf.tables.str_offsets_header_at.spec
  ldb_core.ldb_dwarf.tables.addr_header_at.spec
  ldb_core.ldb_dwarf.tables.list_table_header_at.spec
  ldb_core.ldb_dwarf.tables.section_offset.spec

-- @[step] specifications with postconditions (Proofs/LdbDwarf/Die.lean)
#assert_standard_axioms
  ldb_core.ldb_dwarf.die.Unit.die_at.spec
  ldb_core.ldb_dwarf.die.Unit.next_attr.spec
  ldb_core.ldb_dwarf.die.Unit.skip_attrs.spec
  ldb_core.ldb_dwarf.die.Unit.attrs_end.spec
  ldb_core.ldb_dwarf.die.Unit.attr.spec
  ldb_core.ldb_dwarf.die.Unit.skip_children.spec
  ldb_core.ldb_dwarf.die.Unit.sibling.spec
  ldb_core.ldb_dwarf.die.Unit.first_child.spec
  ldb_core.ldb_dwarf.die.Unit.collect_bases.spec
  ldb_core.ldb_dwarf.die.Unit.bases.spec

-- @[step] specifications with postconditions (Proofs/LdbDwarf/Lists.lean)
#assert_standard_axioms
  ldb_core.ldb_dwarf.lists.rnglist_entry_at.spec
  ldb_core.ldb_dwarf.lists.range_v4_entry_at.spec
  ldb_core.ldb_dwarf.lists.loclist_entry_at.spec
  ldb_core.ldb_dwarf.lists.loc_v4_entry_at.spec
  ldb_core.ldb_dwarf.lists.expr_at.spec
  ldb_core.ldb_dwarf.lists.loc_step.spec
  ldb_core.ldb_dwarf.lists.next_range.spec
  ldb_core.ldb_dwarf.lists.next_location.spec

-- Everything else: private helpers, loop bodies, derived Clone/PartialEq (Derived.lean)
#assert_standard_axioms_in_modules Proofs.LdbDwarf
