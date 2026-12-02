/-
L1 for `core/ldb-expr`, stated plainly (`Total (f …)`: returns `ok`, no panic, overflow,
out-of-bounds access or divergence) for every input, and the main results:

* `op_at_bounds`: a decoded operation lies inside the expression and the decoder advances.
* `location_inv`, `value_inv`, `with_value_inv`, `step_inv`, `run_inv`: the state invariant
  `Inv` (stack length `≤ 64`, call depth `≤ 8`) is established by the constructors and
  preserved by every `step` (so by `run`).
* `push_overflow`: a push onto a full stack is `Err StackOverflow`.
* `step_not_out_of_fuel`, `run_out_of_fuel`, `run_result`: `run` performs at most `fuel` steps
  and returns `OutOfFuel` only after `fuel` steps that all returned `Continue`.
-/
import Proofs.LdbExpr.Step
import Proofs.LdbExpr.Derived

open Aeneas Aeneas.Std Result

namespace ldb_core.ldb_expr

open eval op

theorem ok_post {α : Type} {m : Result α} {p : α → Prop} {x : α} (h : m ⦃ p ⦄)
    (hx : m = ok x) : p x := by
  obtain ⟨y, hy, hp⟩ := exists_ok_of_spec h
  rw [hx] at hy
  have : x = y := by simpa using hy
  subst this; exact hp

/-! ## L1 -/

theorem uleb_total (b : Slice Std.U8) (o : Std.Usize) : Total (uleb b o) := total_of_spec (uleb.spec b o)
theorem sleb_total (b : Slice Std.U8) (o : Std.Usize) : Total (sleb b o) := total_of_spec (sleb.spec b o)
theorem leb_error_total (e : ldb_bytes.leb128.Error) : Total (leb_error e) :=
  total_of_spec (leb_error.spec e)
theorem is_valid_total (e : Encoding) : Total (Encoding.is_valid e) :=
  total_of_spec (Encoding.is_valid.spec e)
theorem ref_size_total (e : Encoding) : Total (Encoding.ref_size e) :=
  total_of_spec (Encoding.ref_size.spec e)
theorem uint_at_total (b : Slice Std.U8) (o : Std.Usize) (n : Std.U8) : Total (uint_at b o n) :=
  total_of_spec (uint_at.spec b o n)
theorem le_bytes_total (b : Slice Std.U8) (o : Std.Usize) (n : Std.U8) :
    Total (le_bytes b o n) := total_of_spec (le_bytes.spec b o n)
theorem byte_total (b : Slice Std.U8) (o : Std.Usize) : Total (op.byte b o) :=
  total_of_spec (byte.spec b o)
theorem branch_total (b : Slice Std.U8) (o : Std.Usize) : Total (op.branch b o) :=
  total_of_spec (branch.spec b o)
theorem sext_bytes_total (v : Std.U64) (n : Std.U8) : Total (sext_bytes v n) :=
  total_of_spec (sext_bytes.spec v n)
theorem fixed_const_total (b : Slice Std.U8) (o : Std.Usize) (n : Std.U8) (s : Bool) :
    Total (fixed_const b o n s) := total_of_spec (fixed_const.spec b o n s)
theorem block_total (b : Slice Std.U8) (o : Std.Usize) : Total (block b o) :=
  total_of_spec (block.spec b o)
theorem encoded_addr_total (b : Slice Std.U8) (o : Std.Usize) (e : Encoding) :
    Total (encoded_addr b o e) := total_of_spec (encoded_addr.spec b o e)
theorem decode_typed_total (b : Slice Std.U8) (c : Std.U8) (o : Std.Usize) (e : Encoding) :
    Total (decode_typed b c o e) := total_of_spec (decode_typed.spec b c o e)
theorem decode_rest_total (b : Slice Std.U8) (c : Std.U8) (o : Std.Usize) (e : Encoding) :
    Total (decode_rest b c o e) := total_of_spec (decode_rest.spec b c o e)
theorem decode_other_total (b : Slice Std.U8) (c : Std.U8) (o : Std.Usize) (e : Encoding) :
    Total (decode_other b c o e) := total_of_spec (decode_other.spec b c o e)
theorem op_at_total (b : Slice Std.U8) (o : Std.Usize) (e : Encoding) : Total (op_at b o e) :=
  total_of_spec (op_at.spec b o e)

theorem mask_total (b : Std.U64) (n : Std.U8) : Total (mask b n) := total_of_spec (mask.spec b n)
theorem sext_total (b : Std.U64) (n : Std.U8) : Total (sext b n) := total_of_spec (sext.spec b n)
theorem push_total (s : State) (v : Value) : Total (push s v) := total_of_spec (push.spec s v)
theorem pop_total (s : State) : Total (pop s) := total_of_spec (pop.spec s)
theorem peek_total (s : State) (i : Std.Usize) : Total (peek s i) := total_of_spec (peek.spec s i)
theorem poke_total (s : State) (i : Std.Usize) (v : Value) : Total (poke s i v) :=
  total_of_spec (poke.spec s i v)
theorem push_generic_total (s : State) (b : Std.U64) : Total (push_generic s b) :=
  total_of_spec (push_generic.spec s b)
theorem location_total (e : Encoding) (b : Std.U64) : Total (State.location e b) :=
  total_of_spec (State.location.spec e b)
theorem value_total (e : Encoding) (b : Std.U64) : Total (State.value e b) :=
  total_of_spec (State.value.spec e b)
theorem with_value_total (s : State) (v : Std.U64) : Total (State.with_value s v) :=
  total_of_spec (State.with_value.spec s v)
theorem stack_value_total (s : State) (i : Std.Usize) : Total (State.stack_value s i) :=
  total_of_spec (State.stack_value.spec s i)
theorem waiting_total (s : State) : Total (State.waiting s) := total_of_spec (State.waiting.spec s)
theorem sdiv_total (a b : Std.U64) : Total (sdiv a b) := total_of_spec (sdiv.spec a b)
theorem srem_total (a b : Std.U64) : Total (srem a b) := total_of_spec (srem.spec a b)
theorem jump_total (x : Slice Std.U8) (s : State) (o : Std.I16) : Total (jump x s o) :=
  total_of_spec (jump.spec x s o)
theorem unary_total (s : State) (c : Std.U8) (o : Un) : Total (unary s c o) :=
  total_of_spec (unary.spec s c o)
theorem binary_total (s : State) (c : Std.U8) (o : Bin) : Total (binary s c o) :=
  total_of_spec (binary.spec s c o)
theorem comparison_total (s : State) (c : Std.U8) (o : Cmp) : Total (comparison s c o) :=
  total_of_spec (comparison.spec s c o)
theorem piece_total (s : State) (b o : Std.U64) : Total (piece s b o) :=
  total_of_spec (piece.spec s b o)
theorem entry_value_total (x : Slice Std.U8) (s : State) (o n : Std.Usize) :
    Total (entry_value x s o n) := total_of_spec (entry_value.spec x s o n)
theorem exec_total (x : Slice Std.U8) (s : State) (c : Std.U8) (o : Op) : Total (exec x s c o) :=
  total_of_spec (exec.spec x s c o)
theorem answer_total (x : Slice Std.U8) (s : State) (r : Reply) : Total (answer x s r) :=
  total_of_spec (answer.spec x s r)
theorem finish_total (s : State) : Total (finish s) := total_of_spec (finish.spec s)
theorem step_total (x : Slice Std.U8) (s : State) (r : Reply) : Total (step x s r) :=
  total_of_spec (step.spec x s r)
theorem run_total (x : Slice Std.U8) (s : State) (r : Reply) (f : Std.U64) :
    Total (run x s r f) := total_of_spec (run.spec x s r f)

/-! ## Main results -/

/-- **Item 1.** `op_at` advances and stays inside the expression; byte ranges in the
operation lie inside the expression. -/
theorem op_at_bounds (expr : Slice Std.U8) (off : Std.Usize) (enc : Encoding) (o : Op)
    (next : Std.Usize) (h : op_at expr off enc = ok (.Ok (o, next))) :
    off.val < next.val ∧ next.val ≤ expr.length ∧ OpIn expr o := by
  have := ok_post (op_at.spec expr off enc) h
  exact this

/-- **Item 2.** The constructors establish `Inv`. -/
theorem location_inv (enc : Encoding) (b : Std.U64) (s : State)
    (h : State.location enc b = ok (.Ok s)) : Inv s :=
  (ok_post (State.location.spec enc b) h).1

theorem value_inv (enc : Encoding) (b : Std.U64) (s : State)
    (h : State.value enc b = ok (.Ok s)) : Inv s :=
  (ok_post (State.value.spec enc b) h).1

theorem with_value_inv (st : State) (v : Std.U64) (s : State) (hst : Inv st)
    (h : State.with_value st v = ok (.Ok s)) : Inv s := by
  have := ok_post (State.with_value.spec st v) h
  exact ⟨by omega, by rw [this.2.2.1]; exact hst.2⟩

/-- **Item 2.** Every `step` preserves `Inv`, for any expression and reply. -/
theorem step_inv (expr : Slice Std.U8) (st : State) (reply : Reply) (o : Outcome)
    (hst : Inv st) (h : step expr st reply = ok (.Ok o)) : OutInv o :=
  ok_post (step.spec expr st reply) h hst.1 hst.2

/-- **Item 2.** A push onto a full stack is reported as `StackOverflow`. -/
theorem push_overflow (st : State) (v : Value) (h : 64 ≤ st.len.val) :
    push st v = ok (.Err .StackOverflow) := by
  obtain ⟨x, hx, hp⟩ := exists_ok_of_spec (push.spec st v)
  rw [hx]
  cases x with
  | Ok s => exact absurd hp.1 (by omega)
  | Err e => rw [hp.1]

/-- **Item 3.** `step` never returns `OutOfFuel`. -/
theorem step_not_out_of_fuel (expr : Slice Std.U8) (st : State) (reply : Reply) :
    step expr st reply ≠ ok (.Err .OutOfFuel) := by
  intro h
  exact ok_post (step.spec expr st reply) h rfl

/-- **Item 3.** `run` returns `OutOfFuel` only after `fuel` steps, each returning `Continue`. -/
theorem run_out_of_fuel (expr : Slice Std.U8) (st : State) (reply : Reply) (fuel : Std.U64)
    (h : run expr st reply fuel = ok (.Err .OutOfFuel)) :
    ∃ s r, Trace expr st reply fuel.val s r := by
  have := ok_post (run.spec expr st reply fuel) h
  exact this

/-- **Item 3.** Any other result of `run` is the result of step number `k + 1` for some
`k < fuel` (after `k` steps that returned `Continue`), and is not `Continue`. -/
theorem run_result (expr : Slice Std.U8) (st : State) (reply : Reply) (fuel : Std.U64)
    (res : core.result.Result Outcome Error) (hres : res ≠ .Err .OutOfFuel)
    (h : run expr st reply fuel = ok res) :
    ∃ k s r, k < fuel.val ∧ Trace expr st reply k s r ∧ step expr s r = ok res ∧
      ∀ s', res ≠ .Ok (.Continue s') := by
  have := ok_post (run.spec expr st reply fuel) h
  unfold RunPost at this
  split at this
  · exact absurd rfl hres
  · exact this

/-- **Item 2/3.** `run` preserves `Inv`. -/
theorem run_inv (expr : Slice Std.U8) (st : State) (reply : Reply) (fuel : Std.U64) (o : Outcome)
    (hst : Inv st) (h : run expr st reply fuel = ok (.Ok o)) : OutInv o := by
  obtain ⟨k, s, r, _, ht, hs, _⟩ := run_result expr st reply fuel (.Ok o) (by simp) h
  exact step_inv expr s r o (ht.inv hst) hs

end ldb_core.ldb_expr
