/-
Proofs about the Aeneas translation of `core/ldb-inflate/src/lib.rs`
(namespace `ldb_core.ldb_inflate`): the derived `Clone`/`PartialEq` of `Error` are total, and
the `Nonempty Error` instance that `step*` needs for matches with unused binders (see
`Proofs/LdbBytes/Read.lean`).
-/
import Generated.LdbInflate
import Proofs.Common

open Aeneas Aeneas.Std Result

namespace ldb_core.ldb_inflate

instance : Nonempty Error := ⟨.Truncated⟩

@[step] theorem Error.Insts.CoreCloneClone.clone.spec (self : Error) :
    Error.Insts.CoreCloneClone.clone self ⦃ (e : Error) => e = self ⦄ := by
  unfold Error.Insts.CoreCloneClone.clone; step*

@[step] theorem Error.Insts.CoreCmpPartialEqError.eq.spec (self other : Error) :
    Error.Insts.CoreCmpPartialEqError.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Error.Insts.CoreCmpPartialEqError.eq; step*

end ldb_core.ldb_inflate
