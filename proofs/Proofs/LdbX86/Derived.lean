/-
The derived `Clone` and `PartialEq` impls of `core/ldb-x86`, the `From<read::Error>` impl and
the `Insn` accessors are total. (`Debug` impls are excluded from the translation; the
`PartialEq` of `Encoding` is in `Util.lean`, since `decode` uses it.)
-/
import Proofs.LdbX86.Flow

open Aeneas Aeneas.Std Result

namespace ldb_core.ldb_x86

@[step] theorem Error.Insts.CoreCloneClone.clone.spec (self : Error) :
    Error.Insts.CoreCloneClone.clone self ⦃ (e : Error) => e = self ⦄ := by
  unfold Error.Insts.CoreCloneClone.clone; step*
@[step] theorem Error.Insts.CoreCmpPartialEqError.eq.spec (self other : Error) :
    Error.Insts.CoreCmpPartialEqError.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Error.Insts.CoreCmpPartialEqError.eq; step*
@[step] theorem Error.Insts.CoreConvertFromError.from.spec (e : ldb_bytes.read.Error) :
    Error.Insts.CoreConvertFromError.from e ⦃ (e' : Error) => e' = .Truncated ⦄ := by
  unfold Error.Insts.CoreConvertFromError.from; step*

@[step] theorem Encoding.Insts.CoreCloneClone.clone.spec (self : Encoding) :
    Encoding.Insts.CoreCloneClone.clone self ⦃ (e : Encoding) => e = self ⦄ := by
  unfold Encoding.Insts.CoreCloneClone.clone; step*

@[step] theorem Insn.Insts.CoreCloneClone.clone.spec (self : Insn) :
    Insn.Insts.CoreCloneClone.clone self ⦃ (e : Insn) => e = self ⦄ := by
  unfold Insn.Insts.CoreCloneClone.clone; step*
@[step] theorem Insn.Insts.CoreCmpPartialEqInsn.eq.spec (self other : Insn) :
    Insn.Insts.CoreCmpPartialEqInsn.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Insn.Insts.CoreCmpPartialEqInsn.eq; step*

@[step] theorem Insn.modrm_mod.spec (self : Insn) : Insn.modrm_mod self ⦃ _ => True ⦄ := by
  unfold Insn.modrm_mod; step*
@[step] theorem Insn.modrm_reg.spec (self : Insn) : Insn.modrm_reg self ⦃ _ => True ⦄ := by
  unfold Insn.modrm_reg; step*
@[step] theorem Insn.modrm_rm.spec (self : Insn) : Insn.modrm_rm self ⦃ _ => True ⦄ := by
  unfold Insn.modrm_rm; step*

namespace decode
@[step] theorem Prefixes.Insts.CoreCloneClone.clone.spec (self : Prefixes) :
    Prefixes.Insts.CoreCloneClone.clone self ⦃ (e : Prefixes) => e = self ⦄ := by
  unfold Prefixes.Insts.CoreCloneClone.clone; step*
@[step] theorem Prefixes.Insts.CoreCmpPartialEqPrefixes.eq.spec (self other : Prefixes) :
    Prefixes.Insts.CoreCmpPartialEqPrefixes.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Prefixes.Insts.CoreCmpPartialEqPrefixes.eq; step*
end decode

namespace flow
@[step] theorem MemOperand.Insts.CoreCloneClone.clone.spec (self : MemOperand) :
    MemOperand.Insts.CoreCloneClone.clone self ⦃ (e : MemOperand) => e = self ⦄ := by
  unfold MemOperand.Insts.CoreCloneClone.clone; step*
@[step] theorem MemOperand.Insts.CoreCmpPartialEqMemOperand.eq.spec (self other : MemOperand) :
    MemOperand.Insts.CoreCmpPartialEqMemOperand.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold MemOperand.Insts.CoreCmpPartialEqMemOperand.eq; step*

@[step] theorem Operand.Insts.CoreCloneClone.clone.spec (self : Operand) :
    Operand.Insts.CoreCloneClone.clone self ⦃ (e : Operand) => e = self ⦄ := by
  unfold Operand.Insts.CoreCloneClone.clone; step*
@[step] theorem Operand.Insts.CoreCmpPartialEqOperand.eq.spec (self other : Operand) :
    Operand.Insts.CoreCmpPartialEqOperand.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Operand.Insts.CoreCmpPartialEqOperand.eq
  cases self <;> cases other <;> simp [lift, Operand.read_discriminant] <;> step*

@[step] theorem Flow.Insts.CoreCloneClone.clone.spec (self : Flow) :
    Flow.Insts.CoreCloneClone.clone self ⦃ (e : Flow) => e = self ⦄ := by
  unfold Flow.Insts.CoreCloneClone.clone; step*
@[step] theorem Flow.Insts.CoreCmpPartialEqFlow.eq.spec (self other : Flow) :
    Flow.Insts.CoreCmpPartialEqFlow.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Flow.Insts.CoreCmpPartialEqFlow.eq
  cases self <;> cases other <;> simp [lift, Flow.read_discriminant] <;> step*

@[step] theorem MemAccess.Insts.CoreCloneClone.clone.spec (self : MemAccess) :
    MemAccess.Insts.CoreCloneClone.clone self ⦃ (e : MemAccess) => e = self ⦄ := by
  unfold MemAccess.Insts.CoreCloneClone.clone; step*
@[step] theorem MemAccess.Insts.CoreCmpPartialEqMemAccess.eq.spec (self other : MemAccess) :
    MemAccess.Insts.CoreCmpPartialEqMemAccess.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold MemAccess.Insts.CoreCmpPartialEqMemAccess.eq; step*
end flow

end ldb_core.ldb_x86
