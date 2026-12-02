/-
The derived (and the one hand-written) `Clone` and `PartialEq` impls of `core/ldb-line` are
total. (`Debug` impls are excluded from the translation.)
-/
import Proofs.LdbLine.Util

open Aeneas Aeneas.Std Result

namespace ldb_core.ldb_line

@[step] theorem Error.Insts.CoreCloneClone.clone.spec (self : Error) :
    Error.Insts.CoreCloneClone.clone self ⦃ (e : Error) => e = self ⦄ := by
  unfold Error.Insts.CoreCloneClone.clone; step*
@[step] theorem Error.Insts.CoreCmpPartialEqError.eq.spec (self other : Error) :
    Error.Insts.CoreCmpPartialEqError.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Error.Insts.CoreCmpPartialEqError.eq; step*

@[step] theorem Error.Insts.CoreConvertFromError.from.spec (e : ldb_bytes.read.Error) :
    Error.Insts.CoreConvertFromError.from e ⦃ (e' : Error) => e' = .Truncated ⦄ := by
  unfold Error.Insts.CoreConvertFromError.from; step*

@[step] theorem StrRef.Insts.CoreCloneClone.clone.spec (self : StrRef) :
    StrRef.Insts.CoreCloneClone.clone self ⦃ (e : StrRef) => e = self ⦄ := by
  unfold StrRef.Insts.CoreCloneClone.clone; step*
@[step] theorem StrRef.Insts.CoreCmpPartialEqStrRef.eq.spec (self other : StrRef) :
    StrRef.Insts.CoreCmpPartialEqStrRef.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold StrRef.Insts.CoreCmpPartialEqStrRef.eq
  cases self <;> cases other <;> simp [lift, StrRef.read_discriminant]
  split <;> simp

@[step] theorem Entry.Insts.CoreCloneClone.clone.spec (self : Entry) :
    Entry.Insts.CoreCloneClone.clone self ⦃ (e : Entry) => e = self ⦄ := by
  unfold Entry.Insts.CoreCloneClone.clone; step*
@[step] theorem Entry.Insts.CoreCmpPartialEqEntry.eq.spec (self other : Entry) :
    Entry.Insts.CoreCmpPartialEqEntry.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Entry.Insts.CoreCmpPartialEqEntry.eq
  rcases self with ⟨_, _, _, _, _ | _⟩ <;> rcases other with ⟨_, _, _, _, _ | _⟩ <;> step*

@[step] theorem UnitBounds.Insts.CoreCloneClone.clone.spec (self : UnitBounds) :
    UnitBounds.Insts.CoreCloneClone.clone self ⦃ (e : UnitBounds) => e = self ⦄ := by
  unfold UnitBounds.Insts.CoreCloneClone.clone; step*
@[step] theorem UnitBounds.Insts.CoreCmpPartialEqUnitBounds.eq.spec (self other : UnitBounds) :
    UnitBounds.Insts.CoreCmpPartialEqUnitBounds.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold UnitBounds.Insts.CoreCmpPartialEqUnitBounds.eq; step*

@[step] theorem LineHeader.Insts.CoreCloneClone.clone.spec (self : LineHeader) :
    LineHeader.Insts.CoreCloneClone.clone self ⦃ (e : LineHeader) => e = self ⦄ := by
  unfold LineHeader.Insts.CoreCloneClone.clone; step*
@[step] theorem LineHeader.Insts.CoreCmpPartialEqLineHeader.eq.spec (self other : LineHeader) :
    LineHeader.Insts.CoreCmpPartialEqLineHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold LineHeader.Insts.CoreCmpPartialEqLineHeader.eq; step*

@[step] theorem LineProgram.Insts.CoreCloneClone.clone.spec (self : LineProgram) :
    LineProgram.Insts.CoreCloneClone.clone self ⦃ (e : LineProgram) => e = self ⦄ := by
  unfold LineProgram.Insts.CoreCloneClone.clone; step*

@[step] theorem Value.Insts.CoreCloneClone.clone.spec (self : Value) :
    Value.Insts.CoreCloneClone.clone self ⦃ (e : Value) => e = self ⦄ := by
  unfold Value.Insts.CoreCloneClone.clone; step*
@[step] theorem Value.Insts.CoreCmpPartialEqValue.eq.spec (self other : Value) :
    Value.Insts.CoreCmpPartialEqValue.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Value.Insts.CoreCmpPartialEqValue.eq
  cases self <;> cases other <;> simp [lift, Value.read_discriminant]
  · step*
  · split <;> simp

@[step] theorem program.Registers.Insts.CoreCloneClone.clone.spec (self : program.Registers) :
    program.Registers.Insts.CoreCloneClone.clone self ⦃ (e : program.Registers) => e = self ⦄ := by
  unfold program.Registers.Insts.CoreCloneClone.clone; step*
@[step] theorem program.Registers.Insts.CoreCmpPartialEqRegisters.eq.spec
    (self other : program.Registers) :
    program.Registers.Insts.CoreCmpPartialEqRegisters.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold program.Registers.Insts.CoreCmpPartialEqRegisters.eq; step*

@[step] theorem program.Step.Insts.CoreCloneClone.clone.spec (self : program.Step) :
    program.Step.Insts.CoreCloneClone.clone self ⦃ (e : program.Step) => e = self ⦄ := by
  unfold program.Step.Insts.CoreCloneClone.clone; step*

end ldb_core.ldb_line
