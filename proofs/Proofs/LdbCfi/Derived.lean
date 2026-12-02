/-
The derived `Clone` and `PartialEq` impls of `core/ldb-cfi` (namespace `ldb_core.ldb_cfi`) are
total. `Clone` returns its argument (every type is `Copy`). The derived `eq` of an enum with
data has unreachable arms for mismatched variants (after an equal-discriminant test); they are
closed by case analysis on both values.
-/
import Proofs.LdbCfi.Run
import Proofs.LdbCfi.Hdr

set_option linter.unreachableTactic false
set_option linter.unusedTactic false

open Aeneas Aeneas.Std Result

namespace ldb_core.ldb_cfi

@[step] theorem hdr.HdrHeader.Insts.CoreCloneClone.clone.spec (self : hdr.HdrHeader) :
    hdr.HdrHeader.Insts.CoreCloneClone.clone self ⦃ (x : hdr.HdrHeader) => x = self ⦄ := by
  unfold hdr.HdrHeader.Insts.CoreCloneClone.clone; step*

@[step] theorem hdr.EhFrameHdr.Insts.CoreCloneClone.clone.spec (self : hdr.EhFrameHdr) :
    hdr.EhFrameHdr.Insts.CoreCloneClone.clone self ⦃ (x : hdr.EhFrameHdr) => x = self ⦄ := by
  unfold hdr.EhFrameHdr.Insts.CoreCloneClone.clone; step*

@[step] theorem Error.Insts.CoreCloneClone.clone.spec (self : Error) :
    Error.Insts.CoreCloneClone.clone self ⦃ (x : Error) => x = self ⦄ := by
  unfold Error.Insts.CoreCloneClone.clone; step*

@[step] theorem SectionKind.Insts.CoreCloneClone.clone.spec (self : SectionKind) :
    SectionKind.Insts.CoreCloneClone.clone self ⦃ (x : SectionKind) => x = self ⦄ := by
  unfold SectionKind.Insts.CoreCloneClone.clone; step*

@[step] theorem Bases.Insts.CoreCloneClone.clone.spec (self : Bases) :
    Bases.Insts.CoreCloneClone.clone self ⦃ (x : Bases) => x = self ⦄ := by
  unfold Bases.Insts.CoreCloneClone.clone; step*

@[step] theorem FrameSection.Insts.CoreCloneClone.clone.spec (self : FrameSection) :
    FrameSection.Insts.CoreCloneClone.clone self ⦃ (x : FrameSection) => x = self ⦄ := by
  unfold FrameSection.Insts.CoreCloneClone.clone; step*

@[step] theorem EntryKind.Insts.CoreCloneClone.clone.spec (self : EntryKind) :
    EntryKind.Insts.CoreCloneClone.clone self ⦃ (x : EntryKind) => x = self ⦄ := by
  unfold EntryKind.Insts.CoreCloneClone.clone; step*

@[step] theorem EntryHeader.Insts.CoreCloneClone.clone.spec (self : EntryHeader) :
    EntryHeader.Insts.CoreCloneClone.clone self ⦃ (x : EntryHeader) => x = self ⦄ := by
  unfold EntryHeader.Insts.CoreCloneClone.clone; step*

@[step] theorem Cie.Insts.CoreCloneClone.clone.spec (self : Cie) :
    Cie.Insts.CoreCloneClone.clone self ⦃ (x : Cie) => x = self ⦄ := by
  unfold Cie.Insts.CoreCloneClone.clone; step*

@[step] theorem Fde.Insts.CoreCloneClone.clone.spec (self : Fde) :
    Fde.Insts.CoreCloneClone.clone self ⦃ (x : Fde) => x = self ⦄ := by
  unfold Fde.Insts.CoreCloneClone.clone; step*

@[step] theorem Augmentation.Insts.CoreCloneClone.clone.spec (self : Augmentation) :
    Augmentation.Insts.CoreCloneClone.clone self ⦃ (x : Augmentation) => x = self ⦄ := by
  unfold Augmentation.Insts.CoreCloneClone.clone; step*

@[step] theorem pointer.Pointer.Insts.CoreCloneClone.clone.spec (self : pointer.Pointer) :
    pointer.Pointer.Insts.CoreCloneClone.clone self ⦃ (x : pointer.Pointer) => x = self ⦄ := by
  unfold pointer.Pointer.Insts.CoreCloneClone.clone; step*

@[step] theorem pointer.PointerContext.Insts.CoreCloneClone.clone.spec (self : pointer.PointerContext) :
    pointer.PointerContext.Insts.CoreCloneClone.clone self ⦃ (x : pointer.PointerContext) => x = self ⦄ := by
  unfold pointer.PointerContext.Insts.CoreCloneClone.clone; step*

@[step] theorem program.RegRule.Insts.CoreCloneClone.clone.spec (self : program.RegRule) :
    program.RegRule.Insts.CoreCloneClone.clone self ⦃ (x : program.RegRule) => x = self ⦄ := by
  unfold program.RegRule.Insts.CoreCloneClone.clone; step*

@[step] theorem program.CfaRule.Insts.CoreCloneClone.clone.spec (self : program.CfaRule) :
    program.CfaRule.Insts.CoreCloneClone.clone self ⦃ (x : program.CfaRule) => x = self ⦄ := by
  unfold program.CfaRule.Insts.CoreCloneClone.clone; step*

@[step] theorem program.RuleSet.Insts.CoreCloneClone.clone.spec (self : program.RuleSet) :
    program.RuleSet.Insts.CoreCloneClone.clone self ⦃ (x : program.RuleSet) => x = self ⦄ := by
  unfold program.RuleSet.Insts.CoreCloneClone.clone; step*

@[step] theorem program.Step.Insts.CoreCloneClone.clone.spec (self : program.Step) :
    program.Step.Insts.CoreCloneClone.clone self ⦃ (x : program.Step) => x = self ⦄ := by
  unfold program.Step.Insts.CoreCloneClone.clone; step*

@[step] theorem program.Program.Insts.CoreCloneClone.clone.spec (self : program.Program) :
    program.Program.Insts.CoreCloneClone.clone self ⦃ (x : program.Program) => x = self ⦄ := by
  unfold program.Program.Insts.CoreCloneClone.clone; step*

@[step] theorem pointer.Pointer.Insts.CoreCmpPartialEqPointer.eq.spec (self other : pointer.Pointer) :
    pointer.Pointer.Insts.CoreCmpPartialEqPointer.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold pointer.Pointer.Insts.CoreCmpPartialEqPointer.eq
  cases self <;> cases other <;> simp [lift, read_discriminant, pointer.Pointer.read_discriminant] <;> split <;> simp

@[step] theorem hdr.HdrHeader.Insts.CoreCmpPartialEqHdrHeader.eq.spec (self other : hdr.HdrHeader) :
    hdr.HdrHeader.Insts.CoreCmpPartialEqHdrHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold hdr.HdrHeader.Insts.CoreCmpPartialEqHdrHeader.eq; step*

@[step] theorem Error.Insts.CoreCmpPartialEqError.eq.spec (self other : Error) :
    Error.Insts.CoreCmpPartialEqError.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Error.Insts.CoreCmpPartialEqError.eq; step*

@[step] theorem EntryKind.Insts.CoreCmpPartialEqEntryKind.eq.spec (self other : EntryKind) :
    EntryKind.Insts.CoreCmpPartialEqEntryKind.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold EntryKind.Insts.CoreCmpPartialEqEntryKind.eq
  cases self <;> cases other <;> simp [lift, read_discriminant, EntryKind.read_discriminant] <;> split <;> simp

@[step] theorem EntryHeader.Insts.CoreCmpPartialEqEntryHeader.eq.spec (self other : EntryHeader) :
    EntryHeader.Insts.CoreCmpPartialEqEntryHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold EntryHeader.Insts.CoreCmpPartialEqEntryHeader.eq; step*

@[step] theorem Cie.Insts.CoreCmpPartialEqCie.eq.spec (self other : Cie) :
    Cie.Insts.CoreCmpPartialEqCie.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Cie.Insts.CoreCmpPartialEqCie.eq; step*

@[step] theorem Fde.Insts.CoreCmpPartialEqFde.eq.spec (self other : Fde) :
    Fde.Insts.CoreCmpPartialEqFde.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Fde.Insts.CoreCmpPartialEqFde.eq; step*

@[step] theorem Augmentation.Insts.CoreCmpPartialEqAugmentation.eq.spec (self other : Augmentation) :
    Augmentation.Insts.CoreCmpPartialEqAugmentation.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Augmentation.Insts.CoreCmpPartialEqAugmentation.eq; step*

@[step] theorem program.RegRule.Insts.CoreCmpPartialEqRegRule.eq.spec (self other : program.RegRule) :
    program.RegRule.Insts.CoreCmpPartialEqRegRule.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold program.RegRule.Insts.CoreCmpPartialEqRegRule.eq
  cases self <;> cases other <;> simp [lift, read_discriminant, program.RegRule.read_discriminant] <;> split <;> simp

@[step] theorem program.CfaRule.Insts.CoreCmpPartialEqCfaRule.eq.spec (self other : program.CfaRule) :
    program.CfaRule.Insts.CoreCmpPartialEqCfaRule.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold program.CfaRule.Insts.CoreCmpPartialEqCfaRule.eq
  cases self <;> cases other <;> simp [lift, read_discriminant, program.CfaRule.read_discriminant] <;> split <;> simp

@[step] theorem program.Step.Insts.CoreCmpPartialEqStep.eq.spec (self other : program.Step) :
    program.Step.Insts.CoreCmpPartialEqStep.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold program.Step.Insts.CoreCmpPartialEqStep.eq
  cases self <;> cases other <;> simp [lift, read_discriminant, program.Step.read_discriminant] <;> split <;> simp

@[step] theorem Error.Insts.CoreConvertFromError.from.spec (e : ldb_bytes.read.Error) :
    Error.Insts.CoreConvertFromError.from e ⦃ (x : Error) => x = .Truncated ⦄ := by
  unfold Error.Insts.CoreConvertFromError.from; step*

/-- `augmentation` (the CIE augmentation-string loop) is total. -/
@[step] theorem augmentation.spec (buf : Slice Std.U8) (s s_end data : Std.Usize)
    (ctx : pointer.PointerContext) :
    augmentation buf s s_end data ctx ⦃ (_ : core.result.Result Augmentation Error) => True ⦄ := by
  unfold augmentation; step*

end ldb_core.ldb_cfi
