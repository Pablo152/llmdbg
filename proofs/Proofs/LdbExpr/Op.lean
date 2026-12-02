/-
Proofs about `core/ldb-expr/src/op.rs` (namespace `ldb_core.ldb_expr.op`): the decoder of one
DWARF expression operation.

L1 for every function, and the main property of `op_at`: on `Ok (op, next)`,
`off < next ≤ expr.length`, and every `(offset, length)` range inside `op`
(`ImplicitValue`, `EntryValue`, `ConstType`) lies inside `expr` (`OpIn`).
-/
import Proofs.LdbExpr.Lib

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_expr.op

/-- The byte ranges an operation refers to lie inside `expr`. -/
def OpIn (expr : Slice Std.U8) : Op → Prop
  | .ImplicitValue o n => o.val + n.val ≤ expr.length
  | .EntryValue o n => o.val + n.val ≤ expr.length
  | .ConstType _ o n => o.val + n.val ≤ expr.length
  | _ => True

/-- Postcondition of the decoders that start after the opcode byte, at `p`: the next offset
does not move back, and lies inside `expr` if the operation has operands. -/
def DecPost (expr : Slice Std.U8) (p : Std.Usize) :
    core.result.Result (Op × Std.Usize) Error → Prop
  | .Ok (op, q) => p.val ≤ q.val ∧ (p.val < q.val → q.val ≤ expr.length) ∧ OpIn expr op
  | .Err e => e ≠ .OutOfFuel

/-- Close the goals `step_auto` leaves in a decoder: resolve the `?` branches, then arithmetic. -/
macro "dec_finish" : tactic =>
  `(tactic| ((try simp only [DecPost] at *) <;> resolve_branches <;> (try case_result) <;>
    (try simp_all [OpIn]) <;> (try scalar_tac)))

@[step]
theorem byte.spec (expr : Slice Std.U8) (off : Std.Usize) :
    byte expr off ⦃ (r : core.result.Result (Std.U8 × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => q.val = off.val + 1 ∧ q.val ≤ expr.length
      | .Err e => e ≠ .OutOfFuel ⦄ := by
  unfold byte
  step_auto

@[step]
theorem branch.spec (expr : Slice Std.U8) (off : Std.Usize) :
    branch expr off ⦃ (r : core.result.Result (Std.I16 × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => q.val = off.val + 2 ∧ q.val ≤ expr.length
      | .Err e => e ≠ .OutOfFuel ⦄ := by
  unfold branch
  step_auto

@[step]
theorem sext_bytes.spec (v : Std.U64) (size : Std.U8) :
    sext_bytes v size ⦃ (_ : Std.U64) => True ⦄ := by
  unfold sext_bytes
  split_ifs <;> step*

@[step]
theorem fixed_const.spec (expr : Slice Std.U8) (off : Std.Usize) (size : Std.U8)
    (signed : Bool) :
    fixed_const expr off size signed ⦃ DecPost expr off ⦄ := by
  unfold fixed_const
  step_auto
  all_goals dec_finish

@[step]
theorem block.spec (expr : Slice Std.U8) (off : Std.Usize) :
    block expr off ⦃ (r : core.result.Result (Std.Usize × Std.Usize × Std.Usize) Error) =>
      match r with
      | .Ok (o, n, e) => off.val < o.val ∧ e.val = o.val + n.val ∧ e.val ≤ expr.length
      | .Err e => e ≠ .OutOfFuel ⦄ := by
  unfold block
  step_auto

@[step]
theorem encoded_addr.spec (expr : Slice Std.U8) (p : Std.Usize) (enc : Encoding) :
    encoded_addr expr p enc ⦃ DecPost expr p ⦄ := by
  unfold encoded_addr
  step_auto
  all_goals dec_finish

@[step]
theorem decode_typed.spec (expr : Slice Std.U8) (code : Std.U8) (p : Std.Usize)
    (enc : Encoding) :
    decode_typed expr code p enc ⦃ DecPost expr p ⦄ := by
  unfold decode_typed
  split <;> step_auto <;> dec_finish

@[step]
theorem decode_rest.spec (expr : Slice Std.U8) (code : Std.U8) (p : Std.Usize)
    (enc : Encoding) :
    decode_rest expr code p enc ⦃ DecPost expr p ⦄ := by
  unfold decode_rest
  split <;> step_auto <;> dec_finish

@[step]
theorem decode_other.spec (expr : Slice Std.U8) (code : Std.U8) (p : Std.Usize)
    (enc : Encoding) :
    decode_other expr code p enc ⦃ DecPost expr p ⦄ := by
  unfold decode_other
  split <;> step_auto <;> dec_finish

/-- **`op_at`**: on success the next offset is strictly past `off` and inside `expr`, and
every byte range the operation refers to lies inside `expr`. -/
@[step]
theorem op_at.spec (expr : Slice Std.U8) (off : Std.Usize) (enc : Encoding) :
    op_at expr off enc ⦃ (r : core.result.Result (Op × Std.Usize) Error) =>
      match r with
      | .Ok (op, q) => off.val < q.val ∧ q.val ≤ expr.length ∧ OpIn expr op
      | .Err e => e ≠ .OutOfFuel ⦄ := by
  unfold op_at
  step_auto
  all_goals dec_finish

end ldb_core.ldb_expr.op
