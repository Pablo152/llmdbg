/-
Proofs about the operations of `core/ldb-expr/src/eval.rs` below `exec`/`answer`/`finish`:
L1 for every function, and that each preserves the state invariant `Inv` (stack length
`≤ 64`, call depth `≤ 8`). None of these functions produces `Error::OutOfFuel`.

* `OPost n d r`: for functions returning an `Outcome`, called on a state with stack length `n`
  and call depth `d`: if `n ≤ 64` and `d ≤ 8`, every state in the outcome satisfies `Inv`;
  an error is never `OutOfFuel`.
* `SPost st r`: for functions returning a `State`: the stack bound carries over, the call
  depth is unchanged; an error is never `OutOfFuel`.
-/
import Proofs.LdbExpr.Arith

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_expr.eval

/-- The invariant of every state an outcome carries. -/
def OutInv : Outcome → Prop
  | .Continue s => Inv s
  | .Need s _ => Inv s
  | .Piece s _ => Inv s
  | .Done _ => True

def OPost (n d : Nat) : core.result.Result Outcome Error → Prop
  | .Ok o => n ≤ 64 → d ≤ 8 → OutInv o
  | .Err e => e ≠ .OutOfFuel

def SPost (st : State) : core.result.Result State Error → Prop
  | .Ok s => (st.len.val ≤ 64 → s.len.val ≤ 64) ∧ s.depth = st.depth
  | .Err e => e ≠ .OutOfFuel

/-- Close the goals left by `step_auto` in this file. -/
macro "ev_finish" : tactic =>
  `(tactic| ((try simp only [OPost, SPost, OutInv, Inv, NoFuel] at *) <;> resolve_branches <;>
    (try case_result) <;> (try subst_vars) <;> (try simp_all) <;> (try scalar_tac) <;>
    (try (intros; agrind))))

@[step]
theorem number.spec (reply : Reply) :
    number reply ⦃ NoFuel ⦄ := by
  unfold number; split <;> simp

@[step]
theorem memory.spec (reply : Reply) (size : Std.U8) :
    memory reply size ⦃ NoFuel ⦄ := by
  unfold memory
  step_auto <;> ev_finish

@[step]
theorem base_type.spec (st : State) (die : Std.U64) (reply : Reply) :
    base_type st die reply ⦃ NoFuel ⦄ := by
  unfold base_type
  split <;> (try split_ifs) <;> simp

@[step]
theorem answer_call.spec (st : State) (reply : Reply) :
    answer_call st reply ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold answer_call
  step_auto <;> ev_finish

@[step]
theorem set_loc.spec (st : State) (k : LocKind) :
    set_loc st k ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold set_loc
  cases hm : st.mode <;> simp only [hm] <;> step_auto <;> ev_finish

@[step]
theorem reinterpret.spec (v : Value) (t : «Type») :
    reinterpret v t ⦃ NoFuel ⦄ := by
  unfold reinterpret
  split_ifs <;> simp

@[step]
theorem convert.spec (v : Value) (t : «Type») (code : Std.U8) :
    convert v t code ⦃ NoFuel ⦄ := by
  unfold convert
  step_auto <;> ev_finish

@[step]
theorem load.spec (st : State) (p : Pending) (addr space : Std.U64) (size : Std.U8) (x : Bool) :
    load st p addr space size x ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold load
  step_auto <;> ev_finish

@[step]
theorem deref_type.spec (st : State) (code n : Std.U8) (t addr space : Std.U64) (x : Bool) :
    deref_type st code n t addr space x ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold deref_type
  step_auto <;> ev_finish

@[step]
theorem call.spec (st : State) (q : Request) :
    call st q ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold call
  step_auto <;> ev_finish

@[step]
theorem xderef.spec (st : State) (size : Std.U8) :
    xderef st size ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold xderef
  step_auto <;> ev_finish

@[step]
theorem piece.spec (st : State) (bits offset : Std.U64) :
    piece st bits offset ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold piece
  cases hm : st.mode <;> simp only [hm] <;> step_auto <;> ev_finish

/-- **`jump`**: a branch target inside the expression (or at its end), else `BadBranch`. -/
@[step]
theorem jump.spec (expr : Slice Std.U8) (st : State) (o : Std.I16) :
    jump expr st o ⦃ (r : core.result.Result State Error) =>
      match r with
      | .Ok s => s.len = st.len ∧ s.depth = st.depth ∧ s.pc.val ≤ expr.length
      | .Err e => e = .BadBranch ⦄ := by
  unfold jump
  step_auto <;> ev_finish

@[step]
theorem unary.spec (st : State) (code : Std.U8) (op : Un) :
    unary st code op ⦃ SPost st ⦄ := by
  unfold unary
  step_auto <;> ev_finish

@[step]
theorem operands.spec (st : State) :
    operands st ⦃ (r : core.result.Result (State × Value × Value) Error) =>
      match r with
      | .Ok (s, a, b) => 1 < st.len.val ∧ st.len.val ≤ 64 ∧ s.len.val = st.len.val - 2 ∧
          s.depth = st.depth ∧ frame s = frame st ∧ stk st = b :: a :: stk s ∧ a.ty = b.ty
      | .Err e => e ≠ .OutOfFuel ⦄ := by
  unfold operands
  step_auto <;> ev_finish

@[step]
theorem arith.spec (code : Std.U8) (op : Bin) (a b : Value) :
    arith code op a b ⦃ NoFuel ⦄ := by
  unfold arith
  cases op <;> step_auto <;> ev_finish

@[step]
theorem binary.spec (st : State) (code : Std.U8) (op : Bin) :
    binary st code op ⦃ SPost st ⦄ := by
  unfold binary
  step_auto <;> ev_finish

@[step]
theorem compare_signed.spec (op : Cmp) (p q : Std.I64) :
    compare_signed op p q ⦃ (_ : Bool) => True ⦄ := by
  unfold compare_signed; cases op <;> simp

@[step]
theorem compare_unsigned.spec (op : Cmp) (p q : Std.U64) :
    compare_unsigned op p q ⦃ (_ : Bool) => True ⦄ := by
  unfold compare_unsigned; cases op <;> simp

@[step]
theorem comparison.spec (st : State) (code : Std.U8) (op : Cmp) :
    comparison st code op ⦃ SPost st ⦄ := by
  unfold comparison
  step_auto <;> ev_finish

@[step]
theorem register_of.spec (op : op.Op) : register_of op ⦃ (_ : Option Std.U64) => True ⦄ := by
  unfold register_of; split <;> simp

@[step]
theorem entry_value.spec (expr : Slice Std.U8) (st : State) (off len : Std.Usize) :
    entry_value expr st off len ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold entry_value
  step_auto <;> ev_finish <;> step_auto <;> ev_finish

set_option maxHeartbeats 1000000 in
@[step]
theorem exec_typed.spec (expr : Slice Std.U8) (st : State) (code : Std.U8) (op : op.Op) :
    exec_typed expr st code op ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold exec_typed
  cases op <;> step_auto <;> ev_finish

set_option maxHeartbeats 1000000 in
@[step]
theorem exec_target.spec (expr : Slice Std.U8) (st : State) (code : Std.U8) (op : op.Op) :
    exec_target expr st code op ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold exec_target
  cases op <;> step_auto <;> ev_finish

set_option maxHeartbeats 2000000 in
@[step]
theorem exec.spec (expr : Slice Std.U8) (st : State) (code : Std.U8) (op : op.Op) :
    exec expr st code op ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold exec
  cases op <;> step_auto <;> ev_finish

set_option maxHeartbeats 1000000 in
@[step]
theorem answer.spec (expr : Slice Std.U8) (st : State) (reply : Reply) :
    answer expr st reply ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold answer
  cases h : st.pending <;> simp only [h] <;> step_auto <;> ev_finish

@[step]
theorem final_location.spec (st : State) :
    final_location st ⦃ NoFuel ⦄ := by
  unfold final_location
  cases hl : st.loc <;> simp only [hl] <;> step_auto <;> ev_finish

@[step]
theorem finish.spec (st : State) :
    finish st ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold finish
  cases hl : st.loc <;> simp only [hl] <;> step_auto <;> ev_finish

@[step]
theorem may_follow_location.spec (op : op.Op) :
    may_follow_location op ⦃ (_ : Bool) => True ⦄ := by
  unfold may_follow_location; cases op <;> simp

end ldb_core.ldb_expr.eval
