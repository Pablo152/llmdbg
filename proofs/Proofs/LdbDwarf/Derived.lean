/-
Totality of the trait impls derived in `ldb-dwarf` (`Clone`, `PartialEq`): generated code too,
so it is covered like the rest. The derived `PartialEq` of an enum whose variants carry data
compares discriminants first and then matches both values; its "different variants" arms are
`fail panic` in the translation, unreachable because the discriminants were equal. The proofs
below case-split both values and discharge those arms by computing the discriminants.
-/
import Proofs.LdbDwarf.Lib

set_option linter.unusedTactic false
set_option linter.unreachableTactic false
set_option linter.unusedSimpArgs false
set_option linter.unnecessarySeqFocus false

open Aeneas Aeneas.Std Result

namespace ldb_core

set_option maxHeartbeats 4000000 in
@[step] theorem ldb_dwarf.form.AttrValue.Insts.CoreCmpPartialEqAttrValue.eq.spec (self other : ldb_dwarf.form.AttrValue) :
    ldb_dwarf.form.AttrValue.Insts.CoreCmpPartialEqAttrValue.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.form.AttrValue.Insts.CoreCmpPartialEqAttrValue.eq
  cases self <;> cases other <;>
    simp [ldb_dwarf.form.AttrValue.read_discriminant, lift, core.cmp.impls.PartialEqBool.eq] <;>
    (try split) <;> (try simp) <;> (try step*)

@[step] theorem ldb_dwarf.form.AttrValue.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.form.AttrValue) :
    ldb_dwarf.form.AttrValue.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.form.AttrValue) => True ⦄ := by
  unfold ldb_dwarf.form.AttrValue.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.abbrev.AbbrevDecl.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.abbrev.AbbrevDecl) :
    ldb_dwarf.abbrev.AbbrevDecl.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.abbrev.AbbrevDecl) => True ⦄ := by
  unfold ldb_dwarf.abbrev.AbbrevDecl.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.abbrev.AbbrevDecl.Insts.CoreCmpPartialEqAbbrevDecl.eq.spec (self other : ldb_dwarf.abbrev.AbbrevDecl) :
    ldb_dwarf.abbrev.AbbrevDecl.Insts.CoreCmpPartialEqAbbrevDecl.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.abbrev.AbbrevDecl.Insts.CoreCmpPartialEqAbbrevDecl.eq; step*

@[step] theorem ldb_dwarf.abbrev.AttrSpec.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.abbrev.AttrSpec) :
    ldb_dwarf.abbrev.AttrSpec.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.abbrev.AttrSpec) => True ⦄ := by
  unfold ldb_dwarf.abbrev.AttrSpec.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.abbrev.AttrSpec.Insts.CoreCmpPartialEqAttrSpec.eq.spec (self other : ldb_dwarf.abbrev.AttrSpec) :
    ldb_dwarf.abbrev.AttrSpec.Insts.CoreCmpPartialEqAttrSpec.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.abbrev.AttrSpec.Insts.CoreCmpPartialEqAttrSpec.eq; step*

@[step] theorem ldb_dwarf.abbrev.AbbrevTableInfo.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.abbrev.AbbrevTableInfo) :
    ldb_dwarf.abbrev.AbbrevTableInfo.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.abbrev.AbbrevTableInfo) => True ⦄ := by
  unfold ldb_dwarf.abbrev.AbbrevTableInfo.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.abbrev.AbbrevTableInfo.Insts.CoreCmpPartialEqAbbrevTableInfo.eq.spec (self other : ldb_dwarf.abbrev.AbbrevTableInfo) :
    ldb_dwarf.abbrev.AbbrevTableInfo.Insts.CoreCmpPartialEqAbbrevTableInfo.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.abbrev.AbbrevTableInfo.Insts.CoreCmpPartialEqAbbrevTableInfo.eq; step*

@[step] theorem ldb_dwarf.abbrev.Abbrevs.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.abbrev.Abbrevs) :
    ldb_dwarf.abbrev.Abbrevs.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.abbrev.Abbrevs) => True ⦄ := by
  unfold ldb_dwarf.abbrev.Abbrevs.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.die.Unit.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.die.Unit) :
    ldb_dwarf.die.Unit.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.die.Unit) => True ⦄ := by
  unfold ldb_dwarf.die.Unit.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.die.Die.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.die.Die) :
    ldb_dwarf.die.Die.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.die.Die) => True ⦄ := by
  unfold ldb_dwarf.die.Die.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.die.Die.Insts.CoreCmpPartialEqDie.eq.spec (self other : ldb_dwarf.die.Die) :
    ldb_dwarf.die.Die.Insts.CoreCmpPartialEqDie.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.die.Die.Insts.CoreCmpPartialEqDie.eq; step*

@[step] theorem ldb_dwarf.die.AttrCursor.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.die.AttrCursor) :
    ldb_dwarf.die.AttrCursor.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.die.AttrCursor) => True ⦄ := by
  unfold ldb_dwarf.die.AttrCursor.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.die.AttrCursor.Insts.CoreCmpPartialEqAttrCursor.eq.spec (self other : ldb_dwarf.die.AttrCursor) :
    ldb_dwarf.die.AttrCursor.Insts.CoreCmpPartialEqAttrCursor.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.die.AttrCursor.Insts.CoreCmpPartialEqAttrCursor.eq; step*

@[step] theorem ldb_dwarf.die.UnitBases.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.die.UnitBases) :
    ldb_dwarf.die.UnitBases.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.die.UnitBases) => True ⦄ := by
  unfold ldb_dwarf.die.UnitBases.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.die.UnitBases.Insts.CoreCmpPartialEqUnitBases.eq.spec (self other : ldb_dwarf.die.UnitBases) :
    ldb_dwarf.die.UnitBases.Insts.CoreCmpPartialEqUnitBases.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.die.UnitBases.Insts.CoreCmpPartialEqUnitBases.eq; step*

@[step] theorem ldb_dwarf.form.Encoding.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.form.Encoding) :
    ldb_dwarf.form.Encoding.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.form.Encoding) => True ⦄ := by
  unfold ldb_dwarf.form.Encoding.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.form.Encoding.Insts.CoreCmpPartialEqEncoding.eq.spec (self other : ldb_dwarf.form.Encoding) :
    ldb_dwarf.form.Encoding.Insts.CoreCmpPartialEqEncoding.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.form.Encoding.Insts.CoreCmpPartialEqEncoding.eq; step*

@[step] theorem ldb_dwarf.lists.Range.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.lists.Range) :
    ldb_dwarf.lists.Range.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.lists.Range) => True ⦄ := by
  unfold ldb_dwarf.lists.Range.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.lists.Range.Insts.CoreCmpPartialEqRange.eq.spec (self other : ldb_dwarf.lists.Range) :
    ldb_dwarf.lists.Range.Insts.CoreCmpPartialEqRange.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.lists.Range.Insts.CoreCmpPartialEqRange.eq; step*

@[step] theorem ldb_dwarf.lists.Location.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.lists.Location) :
    ldb_dwarf.lists.Location.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.lists.Location) => True ⦄ := by
  unfold ldb_dwarf.lists.Location.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.lists.Location.Insts.CoreCmpPartialEqLocation.eq.spec (self other : ldb_dwarf.lists.Location) :
    ldb_dwarf.lists.Location.Insts.CoreCmpPartialEqLocation.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.lists.Location.Insts.CoreCmpPartialEqLocation.eq; step*

@[step] theorem ldb_dwarf.lists.ListCursor.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.lists.ListCursor) :
    ldb_dwarf.lists.ListCursor.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.lists.ListCursor) => True ⦄ := by
  unfold ldb_dwarf.lists.ListCursor.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.lists.ListCursor.Insts.CoreCmpPartialEqListCursor.eq.spec (self other : ldb_dwarf.lists.ListCursor) :
    ldb_dwarf.lists.ListCursor.Insts.CoreCmpPartialEqListCursor.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.lists.ListCursor.Insts.CoreCmpPartialEqListCursor.eq; step*

@[step] theorem ldb_dwarf.lists.ListContext.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.lists.ListContext) :
    ldb_dwarf.lists.ListContext.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.lists.ListContext) => True ⦄ := by
  unfold ldb_dwarf.lists.ListContext.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.tables.Sections.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.tables.Sections) :
    ldb_dwarf.tables.Sections.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.tables.Sections) => True ⦄ := by
  unfold ldb_dwarf.tables.Sections.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.tables.StrOffsetsHeader.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.tables.StrOffsetsHeader) :
    ldb_dwarf.tables.StrOffsetsHeader.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.tables.StrOffsetsHeader) => True ⦄ := by
  unfold ldb_dwarf.tables.StrOffsetsHeader.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.tables.StrOffsetsHeader.Insts.CoreCmpPartialEqStrOffsetsHeader.eq.spec (self other : ldb_dwarf.tables.StrOffsetsHeader) :
    ldb_dwarf.tables.StrOffsetsHeader.Insts.CoreCmpPartialEqStrOffsetsHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.tables.StrOffsetsHeader.Insts.CoreCmpPartialEqStrOffsetsHeader.eq; step*

@[step] theorem ldb_dwarf.tables.AddrHeader.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.tables.AddrHeader) :
    ldb_dwarf.tables.AddrHeader.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.tables.AddrHeader) => True ⦄ := by
  unfold ldb_dwarf.tables.AddrHeader.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.tables.AddrHeader.Insts.CoreCmpPartialEqAddrHeader.eq.spec (self other : ldb_dwarf.tables.AddrHeader) :
    ldb_dwarf.tables.AddrHeader.Insts.CoreCmpPartialEqAddrHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.tables.AddrHeader.Insts.CoreCmpPartialEqAddrHeader.eq; step*

@[step] theorem ldb_dwarf.tables.ListTableHeader.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.tables.ListTableHeader) :
    ldb_dwarf.tables.ListTableHeader.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.tables.ListTableHeader) => True ⦄ := by
  unfold ldb_dwarf.tables.ListTableHeader.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.tables.ListTableHeader.Insts.CoreCmpPartialEqListTableHeader.eq.spec (self other : ldb_dwarf.tables.ListTableHeader) :
    ldb_dwarf.tables.ListTableHeader.Insts.CoreCmpPartialEqListTableHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.tables.ListTableHeader.Insts.CoreCmpPartialEqListTableHeader.eq; step*

@[step] theorem ldb_dwarf.unit.InitialLength.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.unit.InitialLength) :
    ldb_dwarf.unit.InitialLength.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.unit.InitialLength) => True ⦄ := by
  unfold ldb_dwarf.unit.InitialLength.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.unit.InitialLength.Insts.CoreCmpPartialEqInitialLength.eq.spec (self other : ldb_dwarf.unit.InitialLength) :
    ldb_dwarf.unit.InitialLength.Insts.CoreCmpPartialEqInitialLength.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.unit.InitialLength.Insts.CoreCmpPartialEqInitialLength.eq; step*

@[step] theorem ldb_dwarf.unit.UnitHeader.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.unit.UnitHeader) :
    ldb_dwarf.unit.UnitHeader.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.unit.UnitHeader) => True ⦄ := by
  unfold ldb_dwarf.unit.UnitHeader.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.unit.UnitHeader.Insts.CoreCmpPartialEqUnitHeader.eq.spec (self other : ldb_dwarf.unit.UnitHeader) :
    ldb_dwarf.unit.UnitHeader.Insts.CoreCmpPartialEqUnitHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.unit.UnitHeader.Insts.CoreCmpPartialEqUnitHeader.eq; step*

@[step] theorem ldb_dwarf.Error.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.Error) :
    ldb_dwarf.Error.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.Error) => True ⦄ := by
  unfold ldb_dwarf.Error.Insts.CoreCloneClone.clone; step*

set_option maxHeartbeats 4000000 in
@[step] theorem ldb_dwarf.Error.Insts.CoreCmpPartialEqError.eq.spec (self other : ldb_dwarf.Error) :
    ldb_dwarf.Error.Insts.CoreCmpPartialEqError.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.Error.Insts.CoreCmpPartialEqError.eq
  cases self <;> cases other <;>
    simp [ldb_dwarf.Error.read_discriminant, lift, core.cmp.impls.PartialEqBool.eq] <;>
    (try split) <;> (try simp) <;> (try step*)

@[step] theorem ldb_dwarf.lists.ListFormat.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.lists.ListFormat) :
    ldb_dwarf.lists.ListFormat.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.lists.ListFormat) => True ⦄ := by
  unfold ldb_dwarf.lists.ListFormat.Insts.CoreCloneClone.clone; step*

set_option maxHeartbeats 4000000 in
@[step] theorem ldb_dwarf.lists.ListFormat.Insts.CoreCmpPartialEqListFormat.eq.spec (self other : ldb_dwarf.lists.ListFormat) :
    ldb_dwarf.lists.ListFormat.Insts.CoreCmpPartialEqListFormat.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.lists.ListFormat.Insts.CoreCmpPartialEqListFormat.eq
  cases self <;> cases other <;>
    simp [ldb_dwarf.lists.ListFormat.read_discriminant, lift, core.cmp.impls.PartialEqBool.eq] <;>
    (try split) <;> (try simp) <;> (try step*)

@[step] theorem ldb_dwarf.lists.RangeListEntry.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.lists.RangeListEntry) :
    ldb_dwarf.lists.RangeListEntry.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.lists.RangeListEntry) => True ⦄ := by
  unfold ldb_dwarf.lists.RangeListEntry.Insts.CoreCloneClone.clone; step*

set_option maxHeartbeats 4000000 in
@[step] theorem ldb_dwarf.lists.RangeListEntry.Insts.CoreCmpPartialEqRangeListEntry.eq.spec (self other : ldb_dwarf.lists.RangeListEntry) :
    ldb_dwarf.lists.RangeListEntry.Insts.CoreCmpPartialEqRangeListEntry.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.lists.RangeListEntry.Insts.CoreCmpPartialEqRangeListEntry.eq
  cases self <;> cases other <;>
    simp [ldb_dwarf.lists.RangeListEntry.read_discriminant, lift, core.cmp.impls.PartialEqBool.eq] <;>
    (try split) <;> (try simp) <;> (try step*)

@[step] theorem ldb_dwarf.lists.LocListEntry.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.lists.LocListEntry) :
    ldb_dwarf.lists.LocListEntry.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.lists.LocListEntry) => True ⦄ := by
  unfold ldb_dwarf.lists.LocListEntry.Insts.CoreCloneClone.clone; step*

set_option maxHeartbeats 4000000 in
@[step] theorem ldb_dwarf.lists.LocListEntry.Insts.CoreCmpPartialEqLocListEntry.eq.spec (self other : ldb_dwarf.lists.LocListEntry) :
    ldb_dwarf.lists.LocListEntry.Insts.CoreCmpPartialEqLocListEntry.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.lists.LocListEntry.Insts.CoreCmpPartialEqLocListEntry.eq
  cases self <;> cases other <;>
    simp [ldb_dwarf.lists.LocListEntry.read_discriminant, lift, core.cmp.impls.PartialEqBool.eq] <;>
    (try split) <;> (try simp) <;> (try step*)

@[step] theorem ldb_dwarf.lists.Step.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.lists.Step) :
    ldb_dwarf.lists.Step.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.lists.Step) => True ⦄ := by
  unfold ldb_dwarf.lists.Step.Insts.CoreCloneClone.clone; step*

set_option maxHeartbeats 4000000 in
@[step] theorem ldb_dwarf.lists.Step.Insts.CoreCmpPartialEqStep.eq.spec (self other : ldb_dwarf.lists.Step) :
    ldb_dwarf.lists.Step.Insts.CoreCmpPartialEqStep.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.lists.Step.Insts.CoreCmpPartialEqStep.eq
  cases self <;> cases other <;>
    simp [ldb_dwarf.lists.Step.read_discriminant, lift, core.cmp.impls.PartialEqBool.eq] <;>
    (try split) <;> (try simp) <;> (try step*)

@[step] theorem ldb_dwarf.lists.LocStep.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.lists.LocStep) :
    ldb_dwarf.lists.LocStep.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.lists.LocStep) => True ⦄ := by
  unfold ldb_dwarf.lists.LocStep.Insts.CoreCloneClone.clone; step*

set_option maxHeartbeats 4000000 in
@[step] theorem ldb_dwarf.lists.LocStep.Insts.CoreCmpPartialEqLocStep.eq.spec (self other : ldb_dwarf.lists.LocStep) :
    ldb_dwarf.lists.LocStep.Insts.CoreCmpPartialEqLocStep.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.lists.LocStep.Insts.CoreCmpPartialEqLocStep.eq
  cases self <;> cases other <;>
    simp [ldb_dwarf.lists.LocStep.read_discriminant, lift, core.cmp.impls.PartialEqBool.eq] <;>
    (try split) <;> (try simp) <;> (try step*)

@[step] theorem ldb_dwarf.die.Attribute.Insts.CoreCloneClone.clone.spec (self : ldb_dwarf.die.Attribute) :
    ldb_dwarf.die.Attribute.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_dwarf.die.Attribute) => True ⦄ := by
  unfold ldb_dwarf.die.Attribute.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_dwarf.die.Attribute.Insts.CoreCmpPartialEqAttribute.eq.spec (self other : ldb_dwarf.die.Attribute) :
    ldb_dwarf.die.Attribute.Insts.CoreCmpPartialEqAttribute.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_dwarf.die.Attribute.Insts.CoreCmpPartialEqAttribute.eq; step*

end ldb_core
