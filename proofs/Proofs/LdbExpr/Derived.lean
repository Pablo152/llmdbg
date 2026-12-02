/-
The derived `Clone` and `PartialEq` impls of `core/ldb-expr` are total (`Debug` impls are
excluded from the translation), and `Clone` is the identity.
-/
import Proofs.LdbExpr.Util

open Aeneas Aeneas.Std Result

namespace ldb_core.ldb_expr

@[step] theorem Error.Insts.CoreConvertFromError.from.spec (e : ldb_bytes.read.Error) :
    Error.Insts.CoreConvertFromError.from e ⦃ (e' : Error) => e' = .Truncated ⦄ := by
  unfold Error.Insts.CoreConvertFromError.from; step*


@[step] theorem eval.Type.Insts.CoreCloneClone.clone.spec (self : eval.«Type») :
    eval.Type.Insts.CoreCloneClone.clone self ⦃ (x : eval.«Type») => x = self ⦄ := by
  unfold eval.Type.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.Type.Insts.CoreCmpPartialEqType.eq.spec (self other : eval.«Type») :
    eval.Type.Insts.CoreCmpPartialEqType.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold eval.Type.Insts.CoreCmpPartialEqType.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem eval.Value.Insts.CoreCloneClone.clone.spec (self : eval.Value) :
    eval.Value.Insts.CoreCloneClone.clone self ⦃ (x : eval.Value) => x = self ⦄ := by
  unfold eval.Value.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.Value.Insts.CoreCmpPartialEqValue.eq.spec (self other : eval.Value) :
    eval.Value.Insts.CoreCmpPartialEqValue.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold eval.Value.Insts.CoreCmpPartialEqValue.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem eval.Mode.Insts.CoreCloneClone.clone.spec (self : eval.Mode) :
    eval.Mode.Insts.CoreCloneClone.clone self ⦃ (x : eval.Mode) => x = self ⦄ := by
  unfold eval.Mode.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.Mode.Insts.CoreCmpPartialEqMode.eq.spec (self other : eval.Mode) :
    eval.Mode.Insts.CoreCmpPartialEqMode.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold eval.Mode.Insts.CoreCmpPartialEqMode.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem eval.Request.Insts.CoreCloneClone.clone.spec (self : eval.Request) :
    eval.Request.Insts.CoreCloneClone.clone self ⦃ (x : eval.Request) => x = self ⦄ := by
  unfold eval.Request.Insts.CoreCloneClone.clone; step*

set_option maxHeartbeats 4000000 in
@[step] theorem eval.Request.Insts.CoreCmpPartialEqRequest.eq.spec (self other : eval.Request) :
    eval.Request.Insts.CoreCmpPartialEqRequest.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold eval.Request.Insts.CoreCmpPartialEqRequest.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem eval.Reply.Insts.CoreCloneClone.clone.spec (self : eval.Reply) :
    eval.Reply.Insts.CoreCloneClone.clone self ⦃ (x : eval.Reply) => x = self ⦄ := by
  unfold eval.Reply.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.Reply.Insts.CoreCmpPartialEqReply.eq.spec (self other : eval.Reply) :
    eval.Reply.Insts.CoreCmpPartialEqReply.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold eval.Reply.Insts.CoreCmpPartialEqReply.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem eval.Location.Insts.CoreCloneClone.clone.spec (self : eval.Location) :
    eval.Location.Insts.CoreCloneClone.clone self ⦃ (x : eval.Location) => x = self ⦄ := by
  unfold eval.Location.Insts.CoreCloneClone.clone; step*

set_option maxHeartbeats 4000000 in
@[step] theorem eval.Location.Insts.CoreCmpPartialEqLocation.eq.spec (self other : eval.Location) :
    eval.Location.Insts.CoreCmpPartialEqLocation.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold eval.Location.Insts.CoreCmpPartialEqLocation.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem eval.Piece.Insts.CoreCloneClone.clone.spec (self : eval.Piece) :
    eval.Piece.Insts.CoreCloneClone.clone self ⦃ (x : eval.Piece) => x = self ⦄ := by
  unfold eval.Piece.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.Piece.Insts.CoreCmpPartialEqPiece.eq.spec (self other : eval.Piece) :
    eval.Piece.Insts.CoreCmpPartialEqPiece.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold eval.Piece.Insts.CoreCmpPartialEqPiece.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem eval.Finished.Insts.CoreCloneClone.clone.spec (self : eval.Finished) :
    eval.Finished.Insts.CoreCloneClone.clone self ⦃ (x : eval.Finished) => x = self ⦄ := by
  unfold eval.Finished.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.Finished.Insts.CoreCmpPartialEqFinished.eq.spec (self other : eval.Finished) :
    eval.Finished.Insts.CoreCmpPartialEqFinished.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold eval.Finished.Insts.CoreCmpPartialEqFinished.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem eval.Outcome.Insts.CoreCloneClone.clone.spec (self : eval.Outcome) :
    eval.Outcome.Insts.CoreCloneClone.clone self ⦃ (x : eval.Outcome) => x = self ⦄ := by
  unfold eval.Outcome.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.LocKind.Insts.CoreCloneClone.clone.spec (self : eval.LocKind) :
    eval.LocKind.Insts.CoreCloneClone.clone self ⦃ (x : eval.LocKind) => x = self ⦄ := by
  unfold eval.LocKind.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.LocKind.Insts.CoreCmpPartialEqLocKind.eq.spec (self other : eval.LocKind) :
    eval.LocKind.Insts.CoreCmpPartialEqLocKind.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold eval.LocKind.Insts.CoreCmpPartialEqLocKind.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem eval.Pending.Insts.CoreCloneClone.clone.spec (self : eval.Pending) :
    eval.Pending.Insts.CoreCloneClone.clone self ⦃ (x : eval.Pending) => x = self ⦄ := by
  unfold eval.Pending.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.State.Insts.CoreCloneClone.clone.spec (self : eval.State) :
    eval.State.Insts.CoreCloneClone.clone self ⦃ (x : eval.State) => x = self ⦄ := by
  unfold eval.State.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.Class.Insts.CoreCloneClone.clone.spec (self : eval.Class) :
    eval.Class.Insts.CoreCloneClone.clone self ⦃ (x : eval.Class) => x = self ⦄ := by
  unfold eval.Class.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.Class.Insts.CoreCmpPartialEqClass.eq.spec (self other : eval.Class) :
    eval.Class.Insts.CoreCmpPartialEqClass.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold eval.Class.Insts.CoreCmpPartialEqClass.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem eval.Un.Insts.CoreCloneClone.clone.spec (self : eval.Un) :
    eval.Un.Insts.CoreCloneClone.clone self ⦃ (x : eval.Un) => x = self ⦄ := by
  unfold eval.Un.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.Bin.Insts.CoreCloneClone.clone.spec (self : eval.Bin) :
    eval.Bin.Insts.CoreCloneClone.clone self ⦃ (x : eval.Bin) => x = self ⦄ := by
  unfold eval.Bin.Insts.CoreCloneClone.clone; step*

@[step] theorem eval.Cmp.Insts.CoreCloneClone.clone.spec (self : eval.Cmp) :
    eval.Cmp.Insts.CoreCloneClone.clone self ⦃ (x : eval.Cmp) => x = self ⦄ := by
  unfold eval.Cmp.Insts.CoreCloneClone.clone; step*

@[step] theorem Error.Insts.CoreCloneClone.clone.spec (self : Error) :
    Error.Insts.CoreCloneClone.clone self ⦃ (x : Error) => x = self ⦄ := by
  unfold Error.Insts.CoreCloneClone.clone; step*

set_option maxHeartbeats 4000000 in
@[step] theorem Error.Insts.CoreCmpPartialEqError.eq.spec (self other : Error) :
    Error.Insts.CoreCmpPartialEqError.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Error.Insts.CoreCmpPartialEqError.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem Encoding.Insts.CoreCloneClone.clone.spec (self : Encoding) :
    Encoding.Insts.CoreCloneClone.clone self ⦃ (x : Encoding) => x = self ⦄ := by
  unfold Encoding.Insts.CoreCloneClone.clone; step*

@[step] theorem Encoding.Insts.CoreCmpPartialEqEncoding.eq.spec (self other : Encoding) :
    Encoding.Insts.CoreCmpPartialEqEncoding.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Encoding.Insts.CoreCmpPartialEqEncoding.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

@[step] theorem op.Op.Insts.CoreCloneClone.clone.spec (self : op.Op) :
    op.Op.Insts.CoreCloneClone.clone self ⦃ (x : op.Op) => x = self ⦄ := by
  unfold op.Op.Insts.CoreCloneClone.clone; step*

set_option maxHeartbeats 4000000 in
@[step] theorem op.Op.Insts.CoreCmpPartialEqOp.eq.spec (self other : op.Op) :
    op.Op.Insts.CoreCmpPartialEqOp.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold op.Op.Insts.CoreCmpPartialEqOp.eq
  repeat' (first | split_ifs | split)
  all_goals (try simp only [lift])
  all_goals (first | (step*; done) | (split_ifs <;> simp; done) | simp)

end ldb_core.ldb_expr
